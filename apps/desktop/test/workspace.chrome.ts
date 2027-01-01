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

async function box(window: EditorWindow, target: string | Locator): Promise<Box> {
  const match = typeof target === "string" ? window.page.locator(target) : target;
  const selector = target.toString();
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

function openingNote(score: Page["score"], part = 0) {
  const cell = score.parts[part]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
  if (cell?.kind !== "notes" || cell.notes.length !== 1 || !cell.notes[0]) {
    throw new Error("one note should own the staff and TAB signs");
  }
  return cell.notes[0];
}

const noteOf = (submission: Submitted) => openingNote(submission.page.score);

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

const paneOrder = ["Editing palette", "Global view", "Inspector"] as const;

async function showWideDuo(window: EditorWindow) {
  const [response] = await Promise.all([
    window.page.waitForResponse(
      (response) =>
        sessionCall(response.request()) === "open" && response.request().postDataJSON().score === "guitarDuo",
    ),
    window.choose("guitarDuo"),
  ]);
  const { ok: original } = (await response.json()) as { ok?: Page };
  if (!original) throw new Error("Rust did not open the Guitar duo");
  expect(original.score.measureCount).toBe(20);
  expect(original.score.parts).toHaveLength(2);
  await window.press(window.shortcuts.zoomIn);
  expect(await window.size()).toBe("125 %");
  const song = window.page.getByRole("tab", { name: "Song" });
  await use(window, song);
  expect(await song.getAttribute("aria-selected")).toBe("true");
  for (const pane of paneOrder) await paneShown(window, pane, true);
  return original;
}

function cssPixel(actual: number, expected: number, label: string) {
  expect(Math.abs(actual - expected), `${label}: expected ${expected}, measured ${actual}`).toBeLessThanOrEqual(1);
}

function contains(outer: Box, inner: Box, label: string) {
  expect(inner.x, label).toBeGreaterThanOrEqual(outer.x - 1);
  expect(inner.y, label).toBeGreaterThanOrEqual(outer.y - 1);
  expect(inner.x + inner.width, label).toBeLessThanOrEqual(outer.x + outer.width + 1);
  expect(inner.y + inner.height, label).toBeLessThanOrEqual(outer.y + outer.height + 1);
}

async function usableControl(window: EditorWindow, control: Locator, region: Box) {
  const bounds = await box(window, control);
  contains(region, bounds, control.toString());
  expect(
    await control.evaluate((element) => {
      const { x, y, width, height } = element.getBoundingClientRect();
      return element.contains(document.elementFromPoint(x + width / 2, y + height / 2));
    }),
    `${control} can receive a pointer hit`,
  ).toBe(true);
  return bounds;
}

async function checkDuoMap(window: EditorWindow, overview: Box) {
  const map = view(window);
  const rows = map.locator("tbody tr");
  expect(await rows.locator(".overview-track-label").allTextContents()).toEqual(["Guitar 1", "Guitar 2"]);
  expect(await window.page.locator(".overview-range").innerText()).toBe("1–16 of 20");
  const mapBounds = await box(window, map);
  contains(overview, mapBounds, "score map");
  // Check content against the scrollport, excluding any scrollbar occupying the border box.
  const clipped = await map.evaluate((map) => {
    const rect = map.getBoundingClientRect();
    const left = rect.left + map.clientLeft;
    const top = rect.top + map.clientTop;
    const right = left + map.clientWidth;
    const bottom = top + map.clientHeight;
    return Array.from(map.querySelectorAll("tr, th, td, button")).flatMap((element) => {
      const item = element.getBoundingClientRect();
      const cut = item.left < left - 1 || item.top < top - 1 || item.right > right + 1 || item.bottom > bottom + 1;
      return cut ? [element.getAttribute("aria-label") ?? element.tagName] : [];
    });
  });
  expect(clipped, "all map rows, labels and cells fit without scrolling").toEqual([]);
  for (const [index, row] of (await rows.all()).entries()) {
    const number = index + 1;
    const names = await row
      .getByRole("button")
      .evaluateAll((buttons) => buttons.map((button) => button.getAttribute("aria-label")));
    expect(names).toEqual([
      `Select track ${number}`,
      ...(index === 0 ? ["Track actions for Guitar 1"] : []),
      `Mute track ${number} (Guitar ${number})`,
      `Solo track ${number} (Guitar ${number})`,
      `Reset preview volume for track ${number} (Guitar ${number})`,
      `Reset preview pan for track ${number} (Guitar ${number})`,
      ...Array.from({ length: 16 }, (_, bar) => `Go to track ${number} bar ${bar + 1}`),
    ]);
  }

  await usableControl(window, map.getByRole("button", { name: "Track actions for Guitar 1", exact: true }), mapBounds);
  await usableControl(
    window,
    window.page.locator(".overview-heading").getByRole("button", { name: "Add guitar", exact: true }),
    overview,
  );

  const preview = window.page.getByRole("group", { name: "Preview level" });
  const previewBounds = await box(window, preview);
  contains(overview, previewBounds, "preview level");
  earlier(mapBounds, previewBounds, "y");
  await usableControl(window, preview.getByRole("button", { name: "Mute preview" }), previewBounds);
  await usableControl(window, preview.getByRole("slider", { name: "Shared preview volume" }), previewBounds);
}

test.concurrent.each([2, 1])("the wide duo frame fits the editor at 125 percent (%ix)", async (scale) => {
  const window = await desk.open({ width: 1668, height: 1014, scale });
  await showWideDuo(window);
  const { page } = window;
  expect(await page.evaluate(() => [innerWidth, innerHeight, devicePixelRatio])).toEqual([1668, 1014, scale]);

  const palette = await box(window, ".editing-palette");
  cssPixel(palette.x + palette.width, 224, "left divider x");
  cssPixel(palette.width, 224, "palette width");
  const [header, documents, main, inspector, overview, footer] = await Promise.all([
    box(window, "header.bar"),
    box(window, ".document-strip"),
    box(window, "main"),
    box(window, ".inspector"),
    box(window, ".global-view"),
    box(window, "footer.bar"),
  ]);
  expect(await topLevel(window)).toEqual([
    "header.bar",
    ".document-strip",
    ".editing-palette",
    "main",
    ".inspector",
    ".global-view",
    "footer.bar",
  ]);
  cssPixel(header.y, 0, "toolbar top");
  cssPixel(header.height, 50, "toolbar height");
  cssPixel(documents.y, 50, "document strip top");
  cssPixel(documents.height, 24, "document strip height");
  for (const centre of [palette, main, inspector]) {
    cssPixel(centre.y, 74, "editor top");
    cssPixel(centre.y + centre.height, 872, "editor bottom");
    earlier(documents, centre, "y");
    earlier(centre, overview, "y");
  }
  cssPixel(main.width, 1203, "score width");
  cssPixel(inspector.x, 1427, "right divider x");
  cssPixel(inspector.width, 241, "inspector width");
  cssPixel(overview.y, 872, "global view top");
  cssPixel(footer.y + footer.height, 1014, "status bottom");
  cssPixel(footer.y + footer.height - overview.y, 142, "bottom area including status");
  earlier(header, documents, "y");
  earlier(palette, main, "x");
  earlier(main, inspector, "x");
  earlier(overview, footer, "y");
  contains(main, await window.sheetClient(), "score scrollport");
  expect(await score(window).evaluate(({ clientHeight, scrollHeight }) => scrollHeight > clientHeight)).toBe(true);
  expect((await window.heads()).length).toBeGreaterThan(0);
  expect((await window.frets()).length).toBeGreaterThan(0);

  const transport = page.getByRole("region", { name: "MIDI preview, all tracks" });
  const transportBounds = await box(window, transport);
  contains(header, transportBounds, "transport");
  await usableControl(window, transport.getByRole("button", { name: "Play MIDI preview" }), transportBounds);
  const field = page.getByRole("textbox", { name: "Bar", exact: true });
  const scope = page.getByRole("status", { name: "Bar action scope", exact: true });
  const fieldBounds = await usableControl(window, field, footer);
  const scopeBounds = await box(window, scope);
  contains(footer, scopeBounds, "edit scope");
  earlier(fieldBounds, scopeBounds, "x");
  expect(await field.inputValue()).toBe("1");
  expect(await scope.innerText()).toContain("Current bar 1 · All tracks");
  const scopeText = await scope.evaluate((element) => {
    const text = document.createRange();
    text.selectNodeContents(element);
    const { x, y, width, height } = text.getBoundingClientRect();
    return { x, y, width, height };
  });
  contains(scopeBounds, scopeText, "edit scope text");
  await checkDuoMap(window, overview);
  await window.goTo(2);
  expect(await field.inputValue()).toBe("2");
  expect(await scope.innerText()).toContain("Current bar 2 · All tracks");
  expect(await window.hasFocus()).toBe(true);
  await noDocumentOverflow(window);
  expect(window.complaints).toEqual([]);
});

async function colorContrast(window: EditorWindow, foreground: string, background: string): Promise<number> {
  const [ink, paper] = await window.page.evaluate(
    ([foreground, background]) => {
      const pixel = new OffscreenCanvas(1, 1).getContext("2d", { willReadFrequently: true });
      if (!pixel) throw new Error("Cannot measure the focus colors");
      return [foreground, background].map((color) => {
        pixel.clearRect(0, 0, 1, 1);
        pixel.fillStyle = color;
        pixel.fillRect(0, 0, 1, 1);
        return Array.from(pixel.getImageData(0, 0, 1, 1).data);
      });
    },
    [foreground, background] as const,
  );
  const luminance = (pixel: number[] | undefined) => {
    const [red, green, blue, alpha] = pixel ?? [];
    if (red === undefined || green === undefined || blue === undefined || alpha !== 255) {
      throw new Error("Expected opaque focus and button colors");
    }
    const linear = (channel: number) => {
      const value = channel / 255;
      return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
    };
    return linear(red) * 0.2126 + linear(green) * 0.7152 + linear(blue) * 0.0722;
  };
  const a = luminance(ink);
  const b = luminance(paper);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

async function checkPressedFocus(window: EditorWindow, control: Locator, hovered: boolean) {
  expect(await control.getAttribute("aria-pressed")).toBe("true");
  await checkFocus(window, control, hovered);
}

async function checkFocus(window: EditorWindow, control: Locator, hovered: boolean, paper = false) {
  const state = await control.evaluate((element, paper) => {
    const { backgroundColor, outlineColor, outlineStyle, outlineWidth } = getComputedStyle(element);
    const background = paper ? element.closest(".sheet") : element;
    return {
      focused: document.activeElement === element && element.matches(":focus-visible"),
      hovered: element.matches(":hover"),
      width: outlineStyle === "none" ? 0 : Number.parseFloat(outlineWidth),
      colors: [outlineColor, background ? getComputedStyle(background).backgroundColor : backgroundColor] as const,
    };
  }, paper);
  expect(state.focused).toBe(true);
  expect(state.hovered).toBe(hovered);
  expect(state.width).toBeGreaterThan(0);
  expect(
    await colorContrast(window, ...state.colors),
    `${control} focus contrast (hover: ${hovered})`,
  ).toBeGreaterThanOrEqual(3);
}

test.each(["paper tuning", "Tuning", "Capo", "Bend"] as const)(
  "keyboard focus contrasts against the actual %s surface",
  async (kind) => {
    const window = await desk.open({ width: 1440, height: 900 });
    const { page } = window;
    try {
      await window.choose("electricGuitar6");
      await window.change("3");
      const tuning = button(window, "Edit tuning from score");
      if (kind === "paper tuning") {
        await page.keyboard.press("Tab");
        await tuning.focus();
        await checkFocus(window, tuning, false, true);
        await tuning.hover();
        await checkFocus(window, tuning, true, true);
        return;
      }

      if (kind === "Tuning") await tuning.click();
      else if (kind === "Capo") await button(window, "Edit capo").click();
      else await button(window, "Bend").click();
      const dialog = page.getByRole("dialog", { name: kind, exact: true });
      const confirm = dialog.getByRole("button", {
        name: kind === "Bend" ? "Apply" : "Adjust the Fingering",
        exact: true,
      });
      if (kind === "Tuning") await dialog.getByRole("textbox", { name: "String 1 pitch" }).fill("F4");
      else if (kind === "Capo") await dialog.getByRole("textbox", { name: "Capo fret" }).fill("2");
      else
        await dialog
          .getByRole("group", { name: "Bend shapes" })
          .getByRole("button", { name: "Bend", exact: true })
          .click();

      const cancel = dialog.getByRole("button", { name: "Cancel", exact: true });
      await cancel.hover();
      await page.keyboard.press("Tab");
      await confirm.focus();
      expect(await confirm.isEnabled()).toBe(true);
      await checkFocus(window, confirm, false);
      await confirm.hover();
      await checkFocus(window, confirm, true);
      await cancel.focus();
      expect(await confirm.evaluate((node) => !node.matches(":focus-visible"))).toBe(true);
      await checkFocus(window, cancel, false);

      if (kind === "Tuning") {
        for (const [pressed, unpressed] of [
          ["Flats", "Sharps"],
          ["Sharps", "Flats"],
        ] as const) {
          const selected = dialog.getByRole("button", { name: pressed, exact: true });
          const other = dialog.getByRole("button", { name: unpressed, exact: true });
          await selected.click();
          await cancel.hover();
          await page.keyboard.press("Tab");
          await selected.focus();
          await checkPressedFocus(window, selected, false);
          await selected.hover();
          await checkPressedFocus(window, selected, true);
          await other.focus();
          expect(await other.getAttribute("aria-pressed")).toBe("false");
          await checkFocus(window, other, false);
        }
      }
      await page.keyboard.press("Escape");
      expect(await dialog.isVisible()).toBe(false);
    } finally {
      await page.close();
    }
  },
);

test.concurrent("wide pane toggles have matching visual and keyboard order and visible states", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  await showWideDuo(window);

  const toggles = [
    window.paneToggle("Editing palette"),
    window.paneToggle("Global view"),
    window.paneToggle("Inspector"),
  ] as const;
  const [palette, global, inspector] = await Promise.all([
    box(window, toggles[0]),
    box(window, toggles[1]),
    box(window, toggles[2]),
  ]);
  earlier(palette, global, "x");
  earlier(global, inspector, "x");

  await toggles[0].focus();
  await window.press("Tab");
  await checkPressedFocus(window, toggles[1], false);
  await toggles[1].hover();
  await checkPressedFocus(window, toggles[1], true);
  await window.press("Tab");
  await checkPressedFocus(window, toggles[2], false);

  const paletteControls = window.page.getByRole("complementary", { name: "Editing palette" });
  const style = (name: string) =>
    paletteControls.getByRole("button", { name, exact: true }).evaluate((element) => {
      const { backgroundColor, borderColor, color } = getComputedStyle(element);
      return { backgroundColor, borderColor, color };
    });
  expect(await button(window, "Quarter").getAttribute("aria-pressed")).toBe("true");
  expect(await button(window, "Eighth").getAttribute("aria-pressed")).toBe("false");
  const ordinary = await style("Eighth");
  expect(await style("Quarter"), "the active rhythm stands out").not.toEqual(ordinary);
  await button(window, "Eighth").hover();
  expect(await style("Eighth"), "the available rhythm shows hover").not.toEqual(ordinary);
  expect(await button(window, "String above").isDisabled()).toBe(true);
  expect(await button(window, "String below").isEnabled()).toBe(true);
  expect((await style("String above")).color, "an unavailable action has a distinct symbol").not.toBe(
    (await style("String below")).color,
  );
  expect(window.complaints).toEqual([]);
});

test.concurrent("the wide duo keeps the same selected pitch across a palette cycle and one Undo", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const original = await showWideDuo(window);
  const { page } = window;
  const guitarOne = openingNote(original.score);
  const guitarTwo = openingNote(original.score, 1);
  const openE = {
    written: { step: "E", octave: 5, alteration: 0 },
    sounding: { step: "E", octave: 4, alteration: 0 },
    midi: 64,
    stop: { string: 1, fret: 0 },
  };
  expect(guitarOne).toMatchObject(openE);
  expect(guitarTwo).toMatchObject(openE);
  expect(guitarTwo.note).not.toBe(guitarOne.note);

  const mutations: string[] = [];
  page.on("request", (request) => {
    const call = sessionCall(request);
    if (call === "submit" || call === "open" || call === "project") mutations.push(call);
  });
  await use(window, page.getByRole("tab", { name: "Track" }));
  const firstBar = view(window).getByRole("button", { name: "Go to track 2 bar 1", exact: true });
  await use(window, firstBar);
  expect(await firstBar.getAttribute("aria-current")).toBe("location");
  const frets = await window.frets();
  expect(frets.map(({ text }) => text)).toEqual(["0", "0"]);
  await window.click(frets[0]);
  expect(await window.text()).toContain("Bar 1, beat 1, string 1: E5, sounds E4, string 1 fret 0");
  expect(await window.marks("selection")).toHaveLength(2);
  expect(mutations).toEqual([]);

  const edited = await window.change("2", "Enter");
  const sharp = {
    note: guitarTwo.note,
    written: { step: "F", octave: 5, alteration: 1 },
    sounding: { step: "F", octave: 4, alteration: 1 },
    midi: 66,
  };
  expect(openingNote(edited.page.score, 1)).toMatchObject({ ...sharp, stop: { string: 1, fret: 2 } });
  expect(BigInt(edited.page.score.revision)).toBe(BigInt(original.score.revision) + 1n);

  const [moved, request] = await Promise.all([
    window.change("Alt+ArrowDown"),
    page.waitForRequest((request) => sessionCall(request) === "submit"),
  ]);
  expect(openingNote(moved.page.score, 1)).toMatchObject({ ...sharp, stop: { string: 2, fret: 7 } });
  expect(openingNote(moved.page.score)).toEqual(guitarOne);
  expect(BigInt(moved.page.score.revision)).toBe(BigInt(edited.page.score.revision) + 1n);
  expect(mutations).toEqual(["submit", "submit"]);

  for (const shown of [false, true]) {
    await window.togglePane("Editing palette");
    await paneShown(window, "Editing palette", shown);
    expect(await window.size()).toBe("125 %");
    expect(await window.text()).toContain("Bar 1, beat 1, string 2: F♯5, sounds F♯4, string 2 fret 7");
    expect(await track(window).innerText()).toContain("String 2, fret 7");
    expect(await firstBar.getAttribute("aria-current")).toBe("location");
    expect(await window.hasFocus()).toBe(true);
    await visibleCaret(window);
    const selection = await window.boxes("selection");
    expect(selection).toHaveLength(2);
    const head = await window.headOf("7");
    const fret = (await window.frets()).find(({ text }) => text === "7");
    const [caret] = await window.marks("caret");
    if (!head || !fret || !caret) throw new Error("The moved note and caret must remain visible in staff and TAB");
    for (const ink of [head, fret]) {
      expect(
        selection.filter(
          (mark) => ink.x >= mark.x && ink.x <= mark.x + mark.width && ink.y >= mark.y && ink.y <= mark.y + mark.height,
        ),
      ).toHaveLength(1);
    }
    expect(Math.hypot(fret.x - caret.x, fret.y - caret.y)).toBeLessThan(4);
    await noDocumentOverflow(window);
  }
  expect(mutations).toEqual(["submit", "submit"]);
  expect(await readScore(window, moved, request)).toEqual(moved.page.score);
  const undone = await window.change(window.shortcuts.undo);
  expect(openingNote(undone.page.score, 1)).toEqual(openingNote(edited.page.score, 1));
  expect(openingNote(undone.page.score)).toEqual(guitarOne);
  expect(BigInt(undone.page.score.revision)).toBe(BigInt(moved.page.score.revision) + 1n);
  expect(mutations).toEqual(["submit", "submit", "submit"]);
  expect(window.complaints).toEqual([]);
});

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
  expect(
    await window.page
      .locator("select")
      .evaluateAll((choices) => choices.map((choice) => choice.getAttribute("aria-label")).sort()),
  ).toEqual(["Open a score", "Preview speed"]);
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
    ["Global view", window.page.getByRole("slider", { name: "Preview volume", exact: true })],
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

test.concurrent.each([
  {
    boundary: "919/920 width",
    below: { width: 919, height: 800 },
    above: { width: 920, height: 800 },
    opens: "Editing palette",
    stays: ["Global view"],
  },
  {
    boundary: "1119/1120 width",
    below: { width: 1119, height: 800 },
    above: { width: 1120, height: 800 },
    opens: "Inspector",
    stays: ["Editing palette", "Global view"],
  },
  {
    boundary: "609/610 height",
    below: { width: 1280, height: 609 },
    above: { width: 1280, height: 610 },
    opens: "Global view",
    stays: ["Editing palette", "Inspector"],
  },
] as const)(
  "pane defaults, choices and focus survive the $boundary boundary",
  async ({ below, above, opens, stays }) => {
    const window = await desk.open(below);
    const { page } = window;
    const controls = {
      "Editing palette": button(window, "Quarter"),
      Inspector: page.getByRole("tab", { name: "Track" }),
      "Global view": page.getByRole("slider", { name: "Preview volume", exact: true }),
    };

    const checkFrame = async (shown: readonly Pane[]) => {
      for (const pane of paneOrder) await paneShown(window, pane, shown.includes(pane));
      await noDocumentOverflow(window);
      await visibleCaret(window);
    };
    const resize = async (size: { width: number; height: number }) => {
      await page.setViewportSize(size);
      await window.settle();
    };
    const focused = (control: Locator) => control.evaluate((element) => document.activeElement === element);

    await checkFrame(stays);
    const surviving = controls[stays[0]];
    await surviving.focus();
    expect(await focused(surviving)).toBe(true);
    await resize(above);
    await checkFrame([...stays, opens]);
    expect(await focused(surviving), "opening another pane leaves focus with its owner").toBe(true);

    const disappearing = controls[opens];
    const toggle = window.paneToggle(opens);
    await disappearing.focus();
    expect(await focused(disappearing)).toBe(true);
    await resize(below);
    await checkFrame(stays);
    expect(await focused(toggle), "the disappearing pane returns focus to its toggle").toBe(true);
    await resize(above);
    await checkFrame([...stays, opens]);
    expect(await focused(toggle), "reopening the pane leaves focus with the toggle").toBe(true);

    await window.togglePane(opens);
    await checkFrame(stays);
    await resize(below);
    await checkFrame(stays);
    await resize(above);
    await checkFrame(stays);
    expect(await focused(toggle), "a deliberate closed choice survives the round trip").toBe(true);
    expect(await button(window, "Undo").isDisabled()).toBe(true);
    expect(window.complaints).toEqual([]);
  },
);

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

test.concurrent("the compact duo shows complete shortcuts for both entry views", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page, shortcuts } = window;
  await window.choose("guitarDuo");
  await window.press(shortcuts.zoomIn);
  expect(await window.size()).toBe("125 %");
  const hints = page.getByRole("list", { name: "Keys", exact: true });

  for (const [viewKey, first] of [
    [shortcuts.tab, "0–9 fret"],
    [shortcuts.staff, "A–G write a pitch"],
  ] as const) {
    await window.press(viewKey);
    const visible = await hints.evaluate((list) => {
      const { x, y } = list.getBoundingClientRect();
      const bounds = {
        left: x + list.clientLeft,
        top: y + list.clientTop,
        right: x + list.clientLeft + list.clientWidth,
        bottom: y + list.clientTop + list.clientHeight,
      };
      return Array.from(list.children).flatMap((hint) => {
        if (getComputedStyle(hint).visibility !== "visible") return [];
        const range = document.createRange();
        range.selectNodeContents(hint);
        const { width, height, left, right, top, bottom } = range.getBoundingClientRect();
        if (
          !width ||
          !height ||
          right <= bounds.left ||
          left >= bounds.right ||
          bottom <= bounds.top ||
          top >= bounds.bottom
        )
          return [];
        return [
          {
            text: hint.textContent?.trim().replace(/\s+/g, " "),
            complete:
              left >= bounds.left - 1 &&
              right <= bounds.right + 1 &&
              top >= bounds.top - 1 &&
              bottom <= bounds.bottom + 1,
          },
        ];
      });
    });
    expect(visible[0], `${first} fits in the compact status area`).toEqual({ text: first, complete: true });
    expect(
      visible.filter(({ complete }) => !complete),
      "only complete hints are shown",
    ).toEqual([]);
    expect(await window.hasFocus()).toBe(true);
    await noDocumentOverflow(window);
  }
  expect(window.complaints).toEqual([]);
});

test.concurrent("the compact duo gives the selected document track a contrasting keyboard outline", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  await window.choose("guitarDuo");
  await window.press(window.shortcuts.zoomIn);
  expect(await window.size()).toBe("125 %");
  const document = window.page.getByRole("region", { name: "Score document", exact: true });
  const fallback = document.getByRole("group", { name: "Score tracks", exact: true });

  for (const shown of [true, false]) {
    for (const pane of ["Inspector", "Global view"] as const) {
      await window.togglePane(pane);
      await paneShown(window, pane, shown);
    }
    expect(await fallback.count()).toBe(shown ? 0 : 1);
  }

  const selected = fallback.getByRole("button", { name: "Select track 1", exact: true });
  const checkSelectedTrack = async (hovered: boolean) => {
    await checkPressedFocus(window, selected, hovered);
    const colors = await selected.evaluate((element) => {
      const { color, backgroundColor } = getComputedStyle(element);
      return [color, backgroundColor] as const;
    });
    expect(
      await colorContrast(window, ...colors),
      `selected track label contrast (hover: ${hovered})`,
    ).toBeGreaterThanOrEqual(4.5);
  };
  await document.getByRole("button", { name: "Project library, Unsaved score", exact: true }).focus();
  await window.press("Tab");
  await checkSelectedTrack(false);
  await selected.hover();
  await checkSelectedTrack(true);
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
    workspaceAudio: {
      time: number;
      contexts: number;
      notes: number;
      atConnect: number;
      admitted: number;
      target: number;
    };
  }
}

/** Install a silent graph before playback can construct an AudioContext. */
function silentPreview(): void {
  const audio = { time: 0, contexts: 0, notes: 0, atConnect: 0, admitted: 0, target: 0 };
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
    createChannelMerger() {
      return { connect() {}, disconnect() {} };
    }

    createGain() {
      let bus = false;
      let volume = 0;
      const gain = {
        get value() {
          return volume;
        },
        set value(value: number) {
          volume = value;
          if (bus) audio.admitted = value;
        },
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
          if (bus) audio.atConnect = gain.value;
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
  const level = page.getByRole("slider", { name: "Preview volume", exact: true });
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
  expect(await page.evaluate(() => globalThis.window.workspaceAudio)).toMatchObject({
    contexts: 1,
    notes: 1,
    atConnect: 0,
  });
  const initial = await page.evaluate(() => globalThis.window.workspaceAudio.admitted);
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

test.each([
  [1024, 800],
  [720, 480],
  [1280, 800],
] as const)("the first detailed map row stays reachable while Playing at %i × %i", async (width, height) => {
  const window = await desk.open({ width, height });
  const { page } = window;
  try {
    await page.evaluate(silentPreview);
    await window.choose("longGuitar");
    if (!(await view(window).isVisible())) await window.togglePane("Global view");
    const region = page.getByRole("region", { name: "Global view", exact: true });
    const timeline = region.getByRole("button", { name: "Whole-score activity" });
    const playing = region.locator(".overview-playing-label");
    const play = button(window, "Play MIDI preview");
    const stop = button(window, "Stop MIDI preview");
    const firstRow = view(window).locator("tbody tr").first();
    const firstCell = view(window).getByRole("button", { name: "Go to bar 1", exact: true });
    const geometry = () =>
      firstRow.evaluate((element) => {
        const map = element.closest(".overview-map");
        const pane = element.closest(".global-view");
        const head = map?.querySelector("thead .overview-track");
        if (!(map instanceof HTMLElement) || !pane || !head) throw new Error("Missing detailed map.");
        const row = element.getBoundingClientRect();
        const port = map.getBoundingClientRect();
        const panel = pane.getBoundingClientRect();
        return {
          rowTop: row.top,
          rowBottom: row.bottom,
          headerBottom: head.getBoundingClientRect().bottom,
          bottom: Math.min(port.top + map.clientTop + map.clientHeight, panel.bottom, innerHeight),
        };
      });
    async function reachesFirstRow() {
      await view(window).evaluate((element) => {
        element.scrollTop = 0;
      });
      const { rowTop, rowBottom, headerBottom, bottom } = await geometry();
      expect.soft(rowTop + 1).toBeGreaterThanOrEqual(headerBottom);
      expect.soft(rowBottom).toBeLessThanOrEqual(bottom + 1);
      const cell = await box(window, firstCell);
      expect(
        await firstCell.evaluate((node, { x, y }) => node.contains(document.elementFromPoint(x, y)), {
          x: cell.x + cell.width / 2,
          y: cell.y + cell.height / 2,
        }),
      ).toBe(true);
      const range = await box(window, timeline);
      expect(range.width).toBeGreaterThan(100);
      expect(range.x + range.width).toBeLessThanOrEqual(width);
      const master = await box(window, region.getByText("Master", { exact: true }));
      const panel = await box(window, region);
      expect(master.y).toBeGreaterThanOrEqual(panel.y);
      expect(master.y + master.height).toBeLessThanOrEqual(panel.y + panel.height);
      expect(master.x + master.width).toBeLessThanOrEqual(width);
      await noDocumentOverflow(window);
    }

    await reachesFirstRow();
    for (const section of [false, true]) {
      if (section) {
        const marker = button(window, "Section marker");
        const showPalette = !(await marker.isVisible());
        if (showPalette) await window.togglePane("Editing palette");
        await marker.click();
        const dialog = page.getByRole("dialog", { name: "Section", exact: true });
        await dialog.getByRole("textbox").fill("Refrain");
        await dialog.getByRole("button", { name: "OK", exact: true }).click();
        await window.settle();
        if (showPalette) await window.togglePane("Editing palette");
        expect(await region.locator("[data-active-section]").count()).toBe(1);
      }
      await play.click();
      await expect.poll(() => playing.innerText()).toMatch(/^Playing 1\b/u);
      await reachesFirstRow();
      await stop.click();
      await playing.waitFor({ state: "detached" });
      await reachesFirstRow();
    }
  } finally {
    await page.close();
  }
});
