import { fileURLToPath } from "node:url";
import type { Locator } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page } from "../src/session/protocol.ts";
import { Desk, type Window as EditorWindow, type Pane, panes } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(async () => {
  await desk?.end();
});

const sheet = (window: EditorWindow) => window.page.getByRole("application", { name: "Score", exact: true });
const tab = (window: EditorWindow, name: "Song" | "Track") => window.page.getByRole("tab", { name, exact: true });
const focused = (control: Locator) => control.evaluate((element) => element === document.activeElement);

async function openElectric() {
  const window = await desk.open({ width: 1668, height: 1014 });
  await window.choose("electricGuitar9");
  await sheet(window).focus();
  await window.press(window.shortcuts.zoomIn);
  expect(await window.size()).toBe("125 %");
  expect(await tab(window, "Track").getAttribute("aria-selected")).toBe("true");
  return window;
}

async function showPane(window: EditorWindow, name: Pane, visible: boolean) {
  expect(await window.paneToggle(name).getAttribute("aria-pressed"), name).toBe(String(visible));
  expect(await window.page.locator(panes[name]).isVisible(), name).toBe(visible);
}

async function expectPage(window: EditorWindow, page: "Song" | "Track") {
  const other = page === "Song" ? "Track" : "Song";
  expect(await tab(window, page).getAttribute("aria-selected")).toBe("true");
  expect(await tab(window, other).getAttribute("aria-selected")).toBe("false");
  expect(await window.page.getByRole("tabpanel", { name: page }).isVisible()).toBe(true);
  expect(await window.page.getByRole("tabpanel", { name: other }).count()).toBe(0);
}

function observeNavigation(window: EditorWindow) {
  const navigations: string[] = [];
  window.page.on("framenavigated", (frame) => {
    if (frame === window.page.mainFrame()) navigations.push(frame.url());
  });
  return navigations;
}

type KeyOptions = Pick<KeyboardEventInit, "altKey" | "ctrlKey" | "metaKey" | "shiftKey" | "isComposing" | "repeat">;

/** A cancelable DOM key event exposes browser-default cancellation independently of Playwright key presses. */
async function dispatchKey(window: EditorWindow, key: string, init?: KeyOptions) {
  const result = await window.page.evaluate(
    ({ key, init }) => {
      let bubbled = false;
      const record = () => (bubbled = true);
      globalThis.addEventListener("keydown", record);
      const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
      try {
        document.activeElement?.dispatchEvent(event);
        return { prevented: event.defaultPrevented, bubbled };
      } finally {
        globalThis.removeEventListener("keydown", record);
      }
    },
    { key, init },
  );
  await window.settle();
  return result;
}

function openingTone(page: Page) {
  const cell = page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
  if (cell?.kind !== "notes" || !cell.notes[0]) throw new Error("Electric 9 has no opening note yet");
  return cell.notes[0];
}

test("F5 and F6 switch the Inspector from the score and pane keys leave the pending fret in place", async () => {
  const window = await openElectric();
  const { page } = window;
  const navigations = observeNavigation(window);
  try {
    await window.press("F5");
    expect(await tab(window, "Song").getAttribute("aria-selected"), "first F5 shows Song").toBe("true");
    expect(await window.hasFocus()).toBe(true);
    expect(await dispatchKey(window, "F5")).toEqual({ prevented: true, bubbled: true });
    await showPane(window, "Inspector", false);
    expect(await window.hasFocus()).toBe(true);
    await window.press("F6");
    await expectPage(window, "Track");
    expect(await window.hasFocus()).toBe(true);

    const placed = await window.change("0");
    const note = openingTone(placed.page);
    let submits = 0;
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") submits += 1;
    });
    await window.press("1");
    const caret = await window.text();
    const drawingRoom = await window.drawingRoom();

    for (const [key, pane, visible] of [
      ["F6", "Inspector", false],
      ["F6", "Inspector", true],
      ["F2", "Editing palette", false],
      ["F8", "Global view", false],
      ["F2", "Editing palette", true],
      ["F8", "Global view", true],
    ] as const) {
      expect((await dispatchKey(window, key)).prevented, key).toBe(true);
      await showPane(window, pane, visible);
      if (visible && pane === "Inspector") await expectPage(window, "Track");
      if (!visible && pane === "Editing palette") expect(await window.drawingRoom()).toBeGreaterThan(drawingRoom);
      expect(await window.hasFocus()).toBe(true);
      expect(await window.text()).toBe(caret);
      expect(await page.locator(".caret").innerText()).toBe("1");
      expect(await window.marks("selection")).toHaveLength(2);
      expect(await window.caretInSight()).toBe(true);
    }
    expect(await window.drawingRoom()).toBe(drawingRoom);
    expect(await window.size()).toBe("125 %");
    expect(submits).toBe(0);
    const changed = await window.change("2");
    expect(changed.page.score.revision).toBe(String(Number(placed.page.score.revision) + 1));
    expect(openingTone(changed.page)).toMatchObject({ note: note.note, stop: { string: 1, fret: 12 } });
    expect(submits).toBe(1);
    expect(navigations).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("Inspector clicks, arrow keys and pane shortcuts share one page selection", async () => {
  const window = await openElectric();
  const { page } = window;
  const navigations = observeNavigation(window);
  try {
    const song = tab(window, "Song");
    const track = tab(window, "Track");
    expect(await song.getAttribute("title")).toBe("Song (F5)");
    expect(await track.getAttribute("title")).toBe("Track (F6)");
    for (const [pane, title] of [
      ["Editing palette", "Editing palette (F2)"],
      ["Global view", "Global view (F8)"],
      ["Inspector", "Inspector (Song F5 · Track F6)"],
    ] as const) {
      expect(await window.paneToggle(pane).getAttribute("title")).toBe(title);
    }
    await song.click();
    await song.click();
    await expectPage(window, "Song");
    await window.togglePane("Inspector");
    await showPane(window, "Inspector", false);
    expect(await focused(window.paneToggle("Inspector"))).toBe(true);
    await window.togglePane("Inspector");
    await expectPage(window, "Song");
    expect(await focused(window.paneToggle("Inspector"))).toBe(true);

    await song.focus();
    await window.press("ArrowRight");
    await expectPage(window, "Track");
    expect(await focused(track)).toBe(true);
    await window.press("ArrowLeft");
    await expectPage(window, "Song");
    expect(await focused(song)).toBe(true);
    const songPage = page.getByRole("tabpanel", { name: "Song" });
    await songPage.focus();
    await window.press("F6");
    await expectPage(window, "Track");
    expect(await focused(track)).toBe(true);
    await window.press("F6");
    await showPane(window, "Inspector", false);
    expect(await focused(window.paneToggle("Inspector"))).toBe(true);
    await window.togglePane("Inspector");
    await expectPage(window, "Track");
    expect(navigations).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("pane shortcuts keep narrow overlays exclusive and respect medium resize and Escape", async () => {
  const window = await openElectric();
  const { page } = window;
  const overlay = () => page.locator(".window").getAttribute("data-overlay");
  const navigations = observeNavigation(window);
  try {
    await page.setViewportSize({ width: 720, height: 480 });
    await window.settle();
    await showPane(window, "Editing palette", false);
    await showPane(window, "Inspector", false);
    await window.press("F8");
    await showPane(window, "Global view", true);
    await window.press("F2");
    expect(await overlay()).toBe("palette");
    await showPane(window, "Inspector", false);
    await window.press("F5");
    expect(await overlay()).toBe("inspector");
    await showPane(window, "Editing palette", false);
    await expectPage(window, "Song");
    expect(await window.hasFocus()).toBe(true);
    await tab(window, "Song").focus();
    await window.press("F6");
    await expectPage(window, "Track");
    expect(await focused(tab(window, "Track"))).toBe(true);
    await window.press("Escape");
    await showPane(window, "Inspector", false);
    expect(await focused(window.paneToggle("Inspector"))).toBe(true);

    await page.setViewportSize({ width: 1024, height: 800 });
    await window.settle();
    await showPane(window, "Editing palette", true);
    await showPane(window, "Inspector", false);
    await window.press("F5");
    expect(await overlay()).toBe("inspector");
    await showPane(window, "Editing palette", true);
    await expectPage(window, "Song");
    await tab(window, "Song").focus();
    await page.setViewportSize({ width: 720, height: 480 });
    await window.settle();
    await showPane(window, "Inspector", false);
    expect(await focused(window.paneToggle("Inspector"))).toBe(true);
    await page.setViewportSize({ width: 1024, height: 800 });
    await window.settle();
    expect(await overlay()).toBe("inspector");
    await expectPage(window, "Song");
    await showPane(window, "Global view", true);
    expect(await focused(window.paneToggle("Inspector"))).toBe(true);
    expect(navigations).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("F5 is canceled during text entry, dialogs, open score menus and import review", async () => {
  const window = await openElectric();
  const { page } = window;
  const navigations = observeNavigation(window);
  try {
    const field = page.getByRole("textbox", { name: "Bar", exact: true });
    await field.fill("");
    await field.evaluate((input) =>
      input.addEventListener("keydown", (event) => event.stopPropagation(), { once: true }),
    );
    expect(await dispatchKey(window, "F5")).toEqual({ prevented: true, bubbled: false });
    await window.press("F2", "F5", "F6", "F8", "2");
    expect(await field.inputValue()).toBe("2");
    expect(await focused(field)).toBe(true);
    await expectPage(window, "Track");
    await showPane(window, "Editing palette", true);
    await showPane(window, "Global view", true);

    await page.getByRole("button", { name: "Edit", exact: true }).click();
    const menu = page.getByRole("menu", { name: "Edit" });
    expect(await menu.isVisible()).toBe(true);
    expect(await dispatchKey(window, "F5")).toEqual({ prevented: true, bubbled: true });
    await window.press("F2", "F5", "F6", "F8");
    expect(await menu.isVisible()).toBe(true);
    await window.press("Escape");
    await expectPage(window, "Track");
    await showPane(window, "Editing palette", true);
    await showPane(window, "Global view", true);

    await tab(window, "Song").click();
    await page.getByRole("button", { name: "Edit song information", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Edit song information" });
    const title = dialog.getByRole("textbox", { name: "Title", exact: true });
    expect(await focused(title)).toBe(true);
    expect(await dispatchKey(window, "F5")).toEqual({ prevented: true, bubbled: false });
    await window.press("F2", "F5", "F6", "F8");
    await title.pressSequentially("Draft");
    expect(await title.inputValue()).toBe("Draft");
    const cancel = dialog.getByRole("button", { name: "Cancel", exact: true });
    await cancel.focus();
    expect(await dispatchKey(window, "F5")).toEqual({ prevented: true, bubbled: false });
    expect(await focused(cancel)).toBe(true);
    expect(await dialog.isVisible()).toBe(true);
    await window.press("Escape");
    await expectPage(window, "Song");
    await showPane(window, "Editing palette", true);
    await showPane(window, "Global view", true);

    const file = fileURLToPath(new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url));
    await page.locator('input[aria-label="Score file"]').setInputFiles(file);
    const review = page.getByRole("region", { name: "Review score import" });
    const decline = review.getByRole("button", { name: "Decline" });
    await decline.waitFor();
    await window.settle();
    expect(await focused(decline)).toBe(true);
    expect(await dispatchKey(window, "F5")).toEqual({ prevented: true, bubbled: true });
    await window.press("F2", "F5", "F6", "F8");
    expect(await review.isVisible()).toBe(true);
    await decline.click();
    await expectPage(window, "Song");
    await showPane(window, "Editing palette", true);
    await showPane(window, "Global view", true);
    expect(await window.size()).toBe("125 %");
    expect(navigations).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("modified, composing, handled and repeated pane keys cannot switch panes", async () => {
  const window = await openElectric();
  const { page } = window;
  const navigations = observeNavigation(window);
  try {
    for (const [key, init] of [
      ["F2", { ctrlKey: true }],
      ["F5", { altKey: true }],
      ["F6", { metaKey: true }],
      ["F8", { shiftKey: true }],
      ["F5", { isComposing: true }],
      ["F8", { isComposing: true }],
    ] as const) {
      expect(await dispatchKey(window, key, init)).toEqual({ prevented: false, bubbled: true });
      await expectPage(window, "Track");
    }
    await sheet(window).evaluate((element) =>
      element.addEventListener("keydown", (event) => event.preventDefault(), { once: true }),
    );
    expect(await dispatchKey(window, "F5")).toEqual({ prevented: true, bubbled: true });
    await expectPage(window, "Track");
    for (const key of ["F2", "F5", "F6", "F8"]) {
      expect(await dispatchKey(window, key, { repeat: true })).toEqual({ prevented: true, bubbled: true });
      await expectPage(window, "Track");
    }
    await showPane(window, "Editing palette", true);
    await showPane(window, "Inspector", true);
    await showPane(window, "Global view", true);
    expect(await window.hasFocus()).toBe(true);
    expect(navigations).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
