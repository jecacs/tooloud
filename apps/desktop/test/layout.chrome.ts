import { afterAll, beforeAll, expect, test } from "vitest";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

async function openSlow(width?: number, height?: number) {
  const window = await desk.open({ path: "test/chrome/slow.html", width, height });
  const asked = () => window.page.evaluate(() => globalThis.window.layouts.length);
  const finish = async (index: number, error?: string) => {
    await window.page.evaluate(
      ([index, error]) => {
        const finish = globalThis.window.layouts[index];
        if (!finish) throw new Error(`Layout ${index} was never requested.`);
        finish(error);
      },
      [index, error] as const,
    );
    await window.settle();
  };
  expect(await asked()).toBe(1);
  await finish(0);
  expect(window.complaints).toEqual([]);
  return { window, asked, finish };
}

test.concurrent("only the latest resize and zoom can supply click targets at the same revision", async () => {
  const { window, asked, finish } = await openSlow();
  const [first, second] = ["beat 1, string 1", "beat 2, string 1"];
  await window.press("7", "ArrowRight", "5");
  await finish(2);
  await finish(1);
  const wide = await window.drawingWidth();
  const wideRoom = await window.drawingRoom();

  await window.page.setViewportSize({ width: 1060, height: 820 });
  await window.settle();
  expect(await asked()).toBe(4);
  expect(await window.drawingRoom()).toBeLessThan(wideRoom);
  await window.click((await window.frets())[0]);
  expect(await window.text()).toContain(second);

  await window.page.setViewportSize({ width: 860, height: 820 });
  await window.settle();
  expect(await asked()).toBe(5);
  await finish(4);
  const narrow = await window.drawingWidth();
  expect(narrow).toBeLessThan(wide);
  expect(narrow).toBeLessThanOrEqual(await window.drawingRoom());
  await window.click((await window.frets())[0]);
  expect(await window.text()).toContain(first);
  const frets = await window.frets();
  expect(frets.map(({ text }) => text)).toEqual(["7", "5"]);
  await finish(3);
  expect(await window.drawingWidth()).toBe(narrow);
  expect(await window.frets()).toEqual(frets);
  await window.click((await window.frets())[1]);
  expect(await window.text()).toContain(second);

  await window.press(window.shortcuts.zoomIn);
  expect(await asked()).toBe(6);
  await window.click((await window.frets())[0]);
  expect(await window.text()).toContain(second);
  await finish(5);
  await window.click((await window.frets())[0]);
  expect(await window.text()).toContain(first);
  expect(await window.hasFocus()).toBe(true);
});

test.concurrent("only an in-flow side pane needs a settled redraw, and a pending choice survives both widths", async () => {
  const { window, asked, finish } = await openSlow(1280);
  const sheet = window.page.locator(".sheet");
  const original = await sheet.elementHandle();
  const text = "Bar 1, beat 1, at D5: empty";
  await window.press(window.shortcuts.staff, "d");
  const choice = window.page.getByRole("listbox", { name: "Ways to play D5" }).getByRole("option", { selected: true });
  expect(await choice.innerText()).toBe("String 2, fret 3");
  expect(await window.text()).toBe(text);
  expect(await asked()).toBe(1);
  const room = await window.drawingRoom();
  const inspectorWidth = await window.page.locator(".inspector").evaluate((pane) => pane.getBoundingClientRect().width);

  for (const [step, shown] of [false, true].entries()) {
    await window.togglePane("Inspector");
    expect(await window.drawingRoom(), `inspector shown ${shown}`).toBe(shown ? room : room + inspectorWidth);
    expect(await asked()).toBe(2 + step);
    expect(await window.isInSight("message")).toBe(true);
    expect(await choice.innerText()).toBe("String 2, fret 3");
    expect(await window.text()).toBe(text);
    await finish(1 + step);
    expect(await asked()).toBe(2 + step);
    expect(await window.isInSight("message")).toBe(true);
    expect(await window.caretInSight()).toBe(true);
  }
  expect(await sheet.evaluate((score, previous) => score === previous, original)).toBe(true);
  await window.togglePane("Global view");
  expect(await window.drawingRoom()).toBe(room);
  expect(await asked()).toBe(3);
  expect(await choice.innerText()).toBe("String 2, fret 3");
  expect(await window.isInSight("message")).toBe(true);
  await window.togglePane("Global view");
  expect(await asked()).toBe(3);
  expect(await window.hasFocus()).toBe(true);

  const note = await window.change("Enter");
  expect(note.page.score.revision).toBe("1");
  await finish(3);
  expect(await window.frets()).toMatchObject([{ text: "3" }]);
  expect(await window.marks("selection")).toHaveLength(2);
  expect(window.complaints).toEqual([]);
});

test.concurrent("old ink and hits stay retired after a guitar is reopened", async () => {
  const { window, asked, finish } = await openSlow();
  await window.press("ArrowRight", "7");
  await finish(1);
  await window.press(window.shortcuts.zoomIn);
  await window.choose("piano");
  await window.choose("guitar");
  expect(await asked()).toBe(5);
  expect(await window.text()).toBe("Bar 1, beat 1, string 1: empty");
  await window.click((await window.frets())[0]);
  expect(await window.text()).toBe("Bar 1, beat 1, string 1: empty");

  await finish(4);
  const tabs = await window.tabClefs();
  expect(tabs.length).toBeGreaterThan(0);
  await finish(3);
  await finish(2);
  expect(await window.tabClefs()).toEqual(tabs);
  expect(await window.heads()).toEqual([]);
  expect(await window.frets()).toEqual([]);

  await window.press("5");
  await finish(5);
  await window.press("ArrowRight");
  await window.click((await window.frets())[0]);
  expect(await window.text()).toContain("beat 1, string 1: A5");
  expect(await window.hasFocus()).toBe(true);
});

test.concurrent("waiting digits appear only on their own drawing", async () => {
  const { window, finish } = await openSlow();
  const caret = window.page.locator(".caret");
  await window.press("0", "ArrowRight", "2");
  expect(await window.text()).toBe("Bar 1, beat 2, string 1: empty");
  expect(await caret.innerText()).toBe("");
  expect(await window.frets()).toEqual([]);

  await finish(1);
  expect(await caret.innerText()).toBe("2");
  expect((await window.frets()).map(({ text }) => text)).toEqual(["0"]);
});

test.concurrent("a fingering can be picked before its drawing arrives", async () => {
  const { window, finish } = await openSlow();
  const sheet = window.page.getByRole("application", { name: "Score" });
  const choices = window.page.getByRole("listbox", { name: "Ways to play D5" });
  const picked = choices.getByRole("option", { selected: true });
  await window.press("0", "ArrowRight", "0", window.shortcuts.staff, "d");
  expect(await choices.isVisible()).toBe(true);
  expect(await window.message()).toContain("Bar 1, beat 2");
  expect(await picked.innerText()).toBe("String 2, fret 3");
  expect(await sheet.getAttribute("aria-activedescendant")).toBe("picked");
  expect(await window.page.locator(".offer").count()).toBe(0);

  await window.click((await window.marks("caret"))[0]);
  expect(await window.text()).toContain("beat 2");
  expect(await window.message()).not.toContain("key waits");
  await window.press("ArrowDown");
  expect(await picked.innerText()).toBe("String 3, fret 7");
  await window.press("Enter");
  expect(await choices.count()).toBe(0);
  expect(await window.text()).toContain("D5, sounds D4, string 3 fret 7");
  expect(await window.frets()).toEqual([]);

  await finish(3);
  const selection = await window.marks("selection");
  expect(selection).toHaveLength(2);
  await finish(2);
  await finish(1);
  expect((await window.frets()).map(({ text }) => text)).toEqual(["0", "7"]);
  expect(await window.marks("selection")).toEqual(selection);
  expect(await window.text()).toContain("beat 2, at D5: D5, sounds D4, string 3 fret 7");
  expect(await window.hasFocus()).toBe(true);
});

test.concurrent("a question inside of a dense bar stays in sight while the score is drawn again", async () => {
  const { window, asked, finish } = await openSlow(720);
  const { zoomIn, staff } = window.shortcuts;
  const finishLast = async () => finish((await asked()) - 1);
  const dense = Array(16).fill(["1", "2", "ArrowRight", "ArrowRight"]).flat();
  await window.press("-", "-", "-", zoomIn, zoomIn, zoomIn, ...dense, ...Array(15).fill("ArrowLeft"), staff, "d");
  await finishLast();
  expect(await window.drawingWidth()).toBeGreaterThan(1500);
  expect(await window.message()).toMatch(/^This pitch needs another string\./);
  expect(await window.isInSight("message")).toBe(true);
  // A new width asks for another drawing. Until it is there, the question stands apart and names its place.
  await window.page.setViewportSize({ width: 760, height: 820 });
  await window.settle();
  expect(await window.message()).toMatch(/^Bar 1, beat 3 1\/8\s+This pitch needs another string\./);
  expect(await window.isInSight("message")).toBe(true);
  await finishLast();
  expect(await window.message()).toMatch(/^This pitch needs another string\./);
  expect(await window.isInSight("message")).toBe(true);
  expect(await window.caretInSight()).toBe(true);
});

test.concurrent("a finding inside of a dense bar stays in sight when the score cannot be drawn again", async () => {
  const { window, asked, finish } = await openSlow(720);
  const { zoomIn } = window.shortcuts;
  const dense = Array(16).fill(["1", "2", "ArrowRight", "ArrowRight"]).flat();
  const conflict = ["1", "2", "ArrowDown", "1", "2", "ArrowUp", "Alt+ArrowDown"];
  await window.press("-", "-", "-", zoomIn, zoomIn, zoomIn, ...dense, ...Array(15).fill("ArrowLeft"), ...conflict);
  await finish((await asked()) - 1);
  expect(await window.drawingWidth()).toBeGreaterThan(1500);
  expect(await window.message()).toBe("One string cannot sound two notes at once.");
  expect(await window.isInSight("message")).toBe(true);
  expect(await window.caretInSight()).toBe(true);
  await window.page.setViewportSize({ width: 760, height: 820 });
  await window.settle();
  await finish((await asked()) - 1, "no room");
  expect(await window.message()).toMatch(/^Bar 1, beat 3 1\/8\s+One string cannot sound two notes at once\.$/);
  expect(await window.isInSight("message")).toBe(true);
  await window.page.getByRole("button", { name: "Try again" }).click();
  await window.settle();
  await finish((await asked()) - 1);
  expect(await window.message()).toBe("One string cannot sound two notes at once.");
  expect(await window.isInSight("message")).toBe(true);
  expect(await window.caretInSight()).toBe(true);
});

test.concurrent("a pending fingering stays actionable after a failure and attaches to the retried drawing", async () => {
  const { window, finish } = await openSlow();
  const sheet = window.page.getByRole("application", { name: "Score" });
  const choices = window.page.getByRole("listbox");
  const offer = window.page.locator(".offer");
  await window.press("0", window.shortcuts.staff, "d");
  expect(await window.message()).toContain("Bar 1, beat 1");
  expect(await choices.isVisible()).toBe(true);
  expect(await offer.count()).toBe(0);
  expect(await sheet.getAttribute("aria-activedescendant")).toBe("picked");

  await finish(1, "no room");
  expect(await window.page.locator(".failure").innerText()).toContain("no room");
  expect(await window.message()).toContain("Bar 1, beat 1");
  expect(await choices.getByRole("option", { selected: true }).innerText()).toBe("String 2, fret 3");
  expect(await offer.count()).toBe(0);
  await window.page.getByRole("button", { name: "Try again" }).click();
  expect(await window.hasFocus()).toBe(true);
  await window.settle();
  await finish(2);
  expect(await window.page.locator(".failure").count()).toBe(0);
  expect(await window.message()).not.toContain("Bar 1, beat 1");
  expect(await offer.innerText()).toBe("3");
  expect(await sheet.getAttribute("aria-activedescendant")).toBe("picked");

  await window.press("Enter");
  await finish(3);
  expect((await window.frets()).map(({ text }) => text)).toEqual(["3"]);
  expect(await choices.count()).toBe(0);
  expect(await window.hasFocus()).toBe(true);
});

test.concurrent("the staff caret follows the selected head of a unison and can still move away", async () => {
  const window = await desk.open();
  await window.press("0", "ArrowDown", "5");
  const [left, right] = await window.heads();
  if (!left || !right) throw new Error("The unison needs both heads.");
  expect(left.x).toBeLessThan(right.x);
  await window.click(left);
  expect(await window.text()).toContain("string 2 fret 5");
  const [onHead] = await window.marks("caret");
  expect(onHead?.x).toBeCloseTo(left.x, 0);
  expect(onHead?.y).toBeCloseTo(left.y, 0);

  await window.press("ArrowUp");
  const [moved] = await window.marks("caret");
  expect(moved?.x).toBeCloseTo(right.x, 0);
  expect(moved?.y).toBeLessThan(left.y);
  expect(await window.text()).toContain("string 2 fret 5");
});

test.concurrent("whole-measure selection reuses a drawing and a retired layout cannot open a measure menu", async () => {
  const { window, asked, finish } = await openSlow();
  const { page, shortcuts } = window;
  const marks = page.locator(".measure-selection");
  const context = page.getByRole("menu", { name: "Measure actions" });
  await page.getByRole("button", { name: "Select bar 1", exact: true }).click();
  await window.settle();
  expect(await marks.count()).toBe(1);
  await window.press(shortcuts.extendBars);
  expect(await marks.count()).toBe(2);
  expect(await asked()).toBe(1);
  expect(await window.boxes("selection")).toHaveLength(0);

  await window.press(shortcuts.zoomIn);
  expect(await asked()).toBe(2);
  const previous = (await window.marks("caret"))[0];
  if (!previous) throw new Error("The old drawing has no caret.");
  await page.mouse.click(previous.x, previous.y, { button: "right" });
  expect(await context.count()).toBe(0);
  expect(await marks.count()).toBe(2);
  await finish(1);
  const newCaret = (await window.marks("caret"))[0];
  if (!newCaret) throw new Error("The zoomed drawing has no caret.");
  await page.mouse.click(newCaret.x, newCaret.y, { button: "right" });
  await context.waitFor();
  expect(await marks.count()).toBe(2);
  await window.press("Escape");
  expect(await context.count()).toBe(0);
  expect(await window.hasFocus()).toBe(true);
  expect(await marks.count()).toBe(2);
  expect(window.complaints).toEqual([]);
});

test.concurrent("a deferred bar shortcut shows its notice on the scrolled sheet", async () => {
  const { window, asked, finish } = await openSlow(1280, 800);
  const { page, shortcuts } = window;
  const beforeOpen = await asked();
  await window.choose("longGuitar");
  expect(await asked()).toBe(beforeOpen + 1);
  await finish(beforeOpen);
  await window.goTo(16);
  expect(await window.text()).toMatch(/^Bar 16, beat 1, string 1:/);
  expect(await window.caretInSight()).toBe(true);

  const scrollTop = () => page.locator(".sheet").evaluate((sheet) => sheet.scrollTop);
  expect(await scrollTop()).toBeGreaterThan(50);
  const notice = page.getByRole("status").filter({ hasText: "Wait for the score drawing before using bar commands." });
  expect(await notice.count()).toBe(0);
  const submitted: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit")
      submitted.push(request.url());
  });
  const redraw = await asked();
  await window.press(shortcuts.zoomIn);
  expect(await asked()).toBe(redraw + 1);
  await window.press(shortcuts.cutBars);
  expect(submitted).toEqual([]);
  expect(await scrollTop()).toBeGreaterThan(50);

  const paper = await window.sheetClient();
  const viewport = page.viewportSize();
  const box = await notice.boundingBox();
  if (!viewport || !box) throw new Error("the viewport or drawing notice has no box");
  expect(box.x).toBeGreaterThanOrEqual(Math.max(0, paper.x));
  expect(box.y).toBeGreaterThanOrEqual(Math.max(0, paper.y));
  expect(box.x + box.width).toBeLessThanOrEqual(Math.min(viewport.width, paper.x + paper.width));
  expect(box.y + box.height).toBeLessThanOrEqual(Math.min(viewport.height, paper.y + paper.height));
  expect(
    await page.evaluate(() => {
      const { documentElement: root, scrollingElement } = document;
      if (!scrollingElement) throw new Error("the page has no scrolling element");
      return [scrollingElement.scrollWidth - root.clientWidth, scrollingElement.scrollHeight - root.clientHeight];
    }),
  ).toEqual([0, 0]);

  await finish(redraw);
  expect(await notice.count()).toBe(0);
  expect(submitted).toEqual([]);
  expect(await window.caretInSight()).toBe(true);
  expect(await window.hasFocus()).toBe(true);
  expect(window.complaints).toEqual([]);
});

test.concurrent("whole-measure shortcuts cannot act on a newer target while selected old ink is visible", async () => {
  const { window, asked, finish } = await openSlow();
  const { page, shortcuts } = window;
  const select = page.getByRole("button", { name: "Select bar 1", exact: true });
  const marks = page.locator(".measure-selection");
  await select.click();
  await window.settle();
  await window.press(shortcuts.extendBars);
  expect(await marks.count()).toBe(2);
  expect(await asked()).toBe(1);

  // Ordinary fret entry continues immediately. The old drawing keeps its selected bars until the new ink arrives.
  const note = await window.change("7");
  expect(note.page.score.revision).toBe("1");
  expect(await asked()).toBe(2);
  expect(await marks.count()).toBe(2);
  const submitted: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit")
      submitted.push(request.url());
  });
  await window.press(shortcuts.cutBars, shortcuts.duplicateBars, shortcuts.pasteBars, "Delete", "Backspace");
  expect(submitted).toEqual([]);
  expect(await page.locator(".bar-drawing-wait").isVisible()).toBe(true);
  expect(await marks.count()).toBe(2);
  const edit = page.getByRole("button", { name: "Edit", exact: true });
  const bar = page.getByRole("button", { name: "Bar", exact: true });
  const menu = page.getByRole("menu");
  await edit.click();
  expect(await menu.count()).toBe(0);
  await bar.click();
  expect(await menu.count()).toBe(0);

  await finish(1);
  expect(await page.locator(".bar-drawing-wait").count()).toBe(0);
  expect((await window.frets()).map(({ text }) => text)).toEqual(["7"]);
  await select.click();
  await window.settle();
  const cleared = await window.change("Delete");
  expect(cleared.reply).toMatchObject({ result: "done", revision: "2" });
  expect(cleared.page.score.measureCount).toBe(8);
  expect(submitted).toHaveLength(1);
  await finish(2);
  expect(await window.frets()).toEqual([]);

  await bar.click();
  const insert = menu.getByRole("menuitem", { name: "Insert bar after" });
  await insert.waitFor();
  await window.press(shortcuts.zoomIn);
  expect(await asked()).toBe(4);
  await insert.click();
  await window.settle();
  expect(submitted).toHaveLength(1);
  expect(await page.locator(".bar-drawing-wait").isVisible()).toBe(true);
  await finish(3);
  await bar.click();
  await insert.click();
  await window.settle();
  expect(submitted).toHaveLength(2);
  expect(window.complaints).toEqual([]);
});
