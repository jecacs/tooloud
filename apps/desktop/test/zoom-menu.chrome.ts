import type { Locator, Page } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const score = (page: Page) => page.getByRole("application", { name: "Score", exact: true });
const zoom = (page: Page) => page.getByRole("menu", { name: "Score zoom", exact: true });
const option = (page: Page, name: string) => zoom(page).getByRole("menuitemradio", { name, exact: true });
const isFocused = (locator: Locator) => locator.evaluate((node) => node === document.activeElement);

function watchSession(page: Page) {
  const calls: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session") calls.push(request.postDataJSON().call);
  });
  return calls;
}

test("applied score zoom updates a persistent status while focus stays with the score", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await score(page).focus();
    const readout = button(page, "Size of the score");
    const status = page.getByRole("group", { name: "Size", exact: true }).getByRole("status");
    const [initialStatus] = await status.elementHandles();

    await window.press(window.shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    expect(await window.hasFocus()).toBe(true);
    expect(await status.count()).toBe(1);
    expect(await status.textContent()).toBe("Score zoom 125 %");
    expect(await status.evaluate((node, initial) => node === initial, initialStatus)).toBe(true);
    expect(await status.evaluate((node) => node.tabIndex)).toBe(-1);

    await window.press(window.shortcuts.zoomOut);
    expect(await status.textContent()).toBe("Score zoom 100 %");
    expect(await window.hasFocus()).toBe(true);
    await readout.click();
    await option(page, "200 %").hover();
    expect(await status.textContent()).toBe("Score zoom 100 %");
    await window.press("ArrowUp");
    expect(await isFocused(option(page, "160 %"))).toBe(true);
    expect(await status.textContent()).toBe("Score zoom 100 %");
    await window.press("Escape");
    expect(await status.textContent()).toBe("Score zoom 100 %");
    expect(await window.hasFocus()).toBe(true);

    await readout.click();
    await option(page, "160 %").click();
    await window.settle();
    expect(await window.size()).toBe("160 %");
    expect(await status.textContent()).toBe("Score zoom 160 %");
    expect(await window.hasFocus()).toBe(true);
    expect(await status.evaluate((node, initial) => node === initial, initialStatus)).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("the score readout opens a menu and applies a size only when confirmed", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await window.goTo(5);
    await score(page).focus();
    const calls = watchSession(page);
    const caret = await window.text();
    expect(caret).toContain("Bar 5, beat 1, string 1:");
    const barActions = page.getByRole("status", { name: "Bar action scope", exact: true });
    const scope = await barActions.innerText();
    const undo = button(page, "Undo");
    const canUndo = await undo.isEnabled();
    expect(await window.size()).toBe("100 %");
    const readout = page.getByLabel("Size of the score", { exact: true });
    const menu = zoom(page);
    await readout.click();
    expect(await menu.count()).toBe(1);
    expect(await readout.getAttribute("aria-haspopup")).toBe("menu");
    expect(await readout.getAttribute("aria-expanded")).toBe("true");
    expect(await readout.getAttribute("aria-controls")).toBe(await menu.getAttribute("id"));
    const items = menu.getByRole("menuitemradio");
    expect(await items.allTextContents()).toEqual(["60 %", "80 %", "✓100 %", "125 %", "160 %", "200 %"]);
    expect(await menu.getByRole("menuitemradio", { checked: true }).count()).toBe(1);
    expect(await option(page, "100 %").getAttribute("aria-checked")).toBe("true");
    expect(await isFocused(option(page, "100 %"))).toBe(true);
    await option(page, "125 %").click();
    await window.settle();
    expect(await window.size()).toBe("125 %");
    expect(await window.text()).toBe(caret);
    expect(await window.caretInSight()).toBe(true);
    expect(await window.hasFocus()).toBe(true);
    expect(await readout.getAttribute("aria-description")).toBe("Current zoom 125 %");
    await readout.click();
    const checked = option(page, "125 %");
    const highlighted = option(page, "200 %");
    await highlighted.hover();
    expect(await isFocused(highlighted)).toBe(true);
    expect(await highlighted.getAttribute("tabindex")).toBe("0");
    expect(await checked.getAttribute("tabindex")).toBe("-1");
    expect(await checked.getAttribute("aria-checked")).toBe("true");
    expect(await highlighted.getAttribute("aria-checked")).toBe("false");
    const background = (row: Locator) => row.evaluate((node) => getComputedStyle(node).backgroundColor);
    expect(await background(highlighted)).toBe("rgb(84, 143, 255)");
    expect(await background(checked)).toBe("rgba(0, 0, 0, 0)");
    await window.press("Escape");
    expect(await menu.count()).toBe(0);
    expect(await readout.getAttribute("aria-expanded")).toBe("false");
    expect(await window.size()).toBe("125 %");
    expect(await window.text()).toBe(caret);
    expect(await window.hasFocus()).toBe(true);

    await readout.click();
    await option(page, "60 %").hover();
    const bar = page.getByRole("textbox", { name: "Bar", exact: true });
    await bar.click();
    expect(await menu.count()).toBe(0);
    expect(await isFocused(bar)).toBe(true);
    expect(await window.size()).toBe("125 %");
    expect(await barActions.innerText()).toBe(scope);
    expect(await undo.isEnabled()).toBe(canUndo);
    expect(calls).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("the compact fixed page keeps the typed fret while browsing, confirming and leaving zoom choices", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  try {
    const readout = button(page, "Size of the score");
    const smaller = button(page, "Smaller");
    const larger = button(page, "Larger");
    const fixed = button(page, "Fixed page width");
    await fixed.click();
    await window.settle();
    expect(await fixed.getAttribute("aria-pressed")).toBe("true");
    expect(await window.drawingRoom()).toBe(1280);
    const calls = watchSession(page);
    await window.press("1");
    const draft = page.locator(".caret.typing");
    expect(await draft.innerText()).toBe("1");
    const caret = await window.text();
    const sheet = await window.sheetClient();
    const initialLarger = await larger.boundingBox();
    await smaller.focus();
    await window.press("Tab");
    expect(await isFocused(readout)).toBe(true);
    await window.press("Enter");
    const menu = zoom(page);
    expect(await isFocused(option(page, "100 %"))).toBe(true);
    const anchor = await readout.boundingBox();
    const popup = await menu.boundingBox();
    if (!anchor || !popup) throw new Error("The zoom popup must be visible");
    expect(anchor.width).toBe(39);
    expect(popup.x).toBe(anchor.x);
    expect(popup.y).toBeGreaterThanOrEqual(anchor.y + anchor.height);
    expect(popup.x + popup.width).toBeLessThanOrEqual(720);
    expect(popup.y + popup.height).toBeLessThanOrEqual(480);
    expect(await larger.boundingBox()).toEqual(initialLarger);
    expect(await window.sheetClient()).toEqual(sheet);
    expect(
      await menu.getByRole("menuitemradio").evaluateAll((rows) =>
        rows.every((row) => {
          const box = row.getBoundingClientRect();
          return row.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2));
        }),
      ),
    ).toBe(true);

    await window.press("Home", "ArrowUp");
    expect(await isFocused(option(page, "200 %"))).toBe(true);
    await window.press("ArrowDown");
    expect(await isFocused(option(page, "60 %"))).toBe(true);
    expect(await option(page, "100 %").getAttribute("aria-checked")).toBe("true");
    expect(await window.size()).toBe("100 %");
    await window.press("Escape");
    expect(await isFocused(readout)).toBe(true);
    expect(await draft.innerText()).toBe("1");

    await window.press("Space", "End", "Enter");
    expect(await menu.count()).toBe(0);
    expect(await isFocused(readout)).toBe(true);
    expect(await window.size()).toBe("200 %");
    expect(await window.drawingRoom()).toBe(2560);
    expect(await larger.isEnabled()).toBe(false);
    await window.press(window.shortcuts.zoomIn);
    expect(await window.size()).toBe("200 %");

    await window.press("Enter", "ArrowUp", "Space");
    expect(await menu.count()).toBe(0);
    expect(await isFocused(readout)).toBe(true);
    expect(await window.size()).toBe("160 %");
    expect(await window.drawingRoom()).toBe(2048);
    expect(await window.text()).toBe(caret);
    expect(await window.caretInSight()).toBe(true);
    expect(await draft.innerText()).toBe("1");

    await window.press("Enter", "Home", "Enter");
    expect(await window.size()).toBe("60 %");
    expect(await smaller.isEnabled()).toBe(false);
    await window.press(window.shortcuts.zoomOut);
    expect(await window.size()).toBe("60 %");
    await window.press(window.shortcuts.resetZoom);
    expect(await window.size()).toBe("100 %");
    await window.press("Enter", "Shift+Tab");
    expect(await menu.count()).toBe(0);
    expect(await isFocused(readout)).toBe(true);
    await window.press("Enter", "Tab");
    expect(await menu.count()).toBe(0);
    expect(await isFocused(larger)).toBe(true);
    await smaller.click();
    expect(await window.size()).toBe("80 %");
    await larger.click();
    await window.settle();
    expect(await window.size()).toBe("100 %");
    expect(await draft.innerText()).toBe("1");
    expect(calls).toEqual([]);

    await score(page).focus();
    await readout.click();
    await window.press("ArrowDown", "Enter");
    expect(await window.size()).toBe("125 %");
    expect(await window.hasFocus()).toBe(true);
    expect(await draft.innerText()).toBe("1");
    expect(calls).toEqual([]);
    const entry = await window.change("2");
    expect(entry.page.score.revision).toBe("1");
    expect(await window.text()).toContain("string 1 fret 12");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a dialog or document replacement retires an open score zoom menu", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page } = window;
  try {
    await window.press("F5");
    const readout = button(page, "Size of the score");
    const menu = zoom(page);
    await readout.click();
    await window.press("End");
    expect(await isFocused(option(page, "200 %"))).toBe(true);
    // Invoke the edit without an outside pointer or a focus change on the initiating button.
    await button(page, "Edit song information").dispatchEvent("click");
    const dialog = page.getByRole("dialog", { name: "Edit song information", exact: true });
    expect(await dialog.count()).toBe(1);
    expect(await page.locator(".zoom-menu").count()).toBe(0);
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    await window.settle();
    expect(await menu.count()).toBe(0);
    expect(await window.size()).toBe("100 %");

    await readout.click();
    await window.press("End");
    expect(await isFocused(option(page, "200 %"))).toBe(true);
    await window.choose("guitarDuo");
    expect(await menu.count()).toBe(0);
    expect(await readout.getAttribute("aria-expanded")).toBe("false");
    expect(await window.size()).toBe("100 %");
    await readout.click();
    expect(await isFocused(option(page, "100 %"))).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
