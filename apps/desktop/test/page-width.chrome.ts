import type { Locator, Page } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page as ScorePage } from "../src/session/protocol.ts";
import { Desk, type Window as EditorWindow } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const fixedWidth = (page: Page) =>
  page.getByRole("group", { name: "Size", exact: true }).getByRole("button", { name: "Fixed page width", exact: true });
const offset = (sheet: Locator) => sheet.evaluate(({ scrollLeft, scrollTop }) => ({ x: scrollLeft, y: scrollTop }));

async function noOuterOverflow(page: Page) {
  expect(
    await page.evaluate(() => {
      const { scrollWidth, clientWidth, scrollHeight, clientHeight } = document.documentElement;
      return [scrollWidth - clientWidth, scrollHeight - clientHeight];
    }),
  ).toEqual([0, 0]);
}

async function checkCredit(window: EditorWindow, sheet: Locator, percent: number) {
  await sheet.evaluate((score) => score.scrollTo(score.scrollWidth, 0));
  const { x, y, width, height } = await window.sheetClient();
  const credit = await window.credit();
  if (!credit) throw new Error("Missing renderer attribution");
  expect(credit.x).toBeGreaterThanOrEqual(x);
  expect(credit.x + credit.width, `Attribution at ${percent}%`).toBeLessThanOrEqual(x + width);
  expect(credit.y).toBeGreaterThanOrEqual(y);
  expect(credit.y + credit.height).toBeLessThanOrEqual(y + height);
}

async function noteMarks(window: EditorWindow) {
  const [head, fret] = (await window.marks("selection")).sort((a, b) => a.y - b.y);
  if (!head || !fret) throw new Error("The linked note must have two marks");
  return [head, fret] as const;
}

async function clickLinkedInk(window: EditorWindow, view: "staff" | "tab") {
  const [head, fret] = await noteMarks(window);
  const target = view === "staff" ? head : fret;
  const glyphs = view === "staff" ? await window.heads() : (await window.frets()).filter(({ text }) => text === "0");
  const ink = glyphs.find(({ x, y }) => Math.hypot(x - target.x, y - target.y) < 8);
  await window.click(ink);
}

test("a fixed page at 125% pans inside the score where the flowing riff fits across", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    const [opened] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.score === "longGuitar",
      ),
      window.choose("longGuitar"),
    ]);
    const { ok: riff } = (await opened.json()) as { ok: ScorePage };
    expect(riff.score.measureCount).toBe(256);
    expect(riff.score.measures.map(({ number }) => number)).toEqual(Array.from({ length: 16 }, (_, i) => i + 1));
    await window.press(window.shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    for (const pane of ["Editing palette", "Global view", "Inspector"] as const) {
      expect(await window.paneToggle(pane).getAttribute("aria-pressed")).toBe("true");
    }
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const fixed = fixedWidth(page);
    expect(await window.drawingWidth()).toBeLessThanOrEqual((await window.sheetClient()).width);
    expect(await fixed.count()).toBe(1);
    expect(await fixed.getAttribute("aria-pressed")).toBe("false");
    expect(await fixed.getAttribute("title")).toBe("Fixed page width");

    await window.goTo(8);
    await window.press("ArrowDown", "ArrowDown", "ArrowDown");
    const note = "Bar 8, beat 1, string 4: D4, sounds D3, string 4 fret 0, quarter";
    expect(await window.text()).toBe(note);
    const scope = page.getByRole("status", { name: "Bar action scope", exact: true });
    const originalScope = await scope.innerText();
    const calls: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session") calls.push(request.postDataJSON().call);
    });
    const history = () => Promise.all([button(page, "Undo").isEnabled(), button(page, "Redo").isEnabled()]);
    const originalHistory = await history();

    await fixed.click();
    await window.settle();
    expect(await fixed.getAttribute("aria-pressed")).toBe("true");
    expect(await window.hasFocus()).toBe(true);
    const drawing = page.locator(".drawing > div");
    const selection = () =>
      page.locator(".selection").evaluateAll((marks) => marks.map((mark) => mark.getAttribute("style")));

    for (const [percent, width, keys] of [
      [125, 1600, []],
      [200, 2560, [window.shortcuts.zoomIn, window.shortcuts.zoomIn]],
      [100, 1280, [window.shortcuts.resetZoom]],
    ] as const) {
      await window.press(...keys);
      expect(await window.size()).toBe(`${percent} %`);
      expect(await window.drawingRoom()).toBe(width);
      expect(await window.text()).toBe(note);
      expect(await window.caretInSight()).toBe(true);

      const originalViewport = await window.sheetClient();
      const inkWidth = await window.drawingWidth();
      expect(inkWidth).toBeGreaterThan(originalViewport.width);
      await checkCredit(window, sheet, percent);
      const installed = await drawing.elementHandle();
      const originalSelection = await selection();

      await window.togglePane("Inspector");
      const wider = await window.sheetClient();
      expect(wider.width).toBeGreaterThan(originalViewport.width);
      await page.setViewportSize({ width: 1360, height: 820 });
      await window.settle();
      const viewport = await window.sheetClient();
      expect(viewport.width).toBeGreaterThan(wider.width);
      expect(await drawing.evaluate((node, before) => node === before, installed)).toBe(true);
      expect(await window.drawingRoom()).toBe(width);
      expect(await window.drawingWidth()).toBe(inkWidth);
      expect(await selection()).toEqual(originalSelection);
      expect(await window.text()).toBe(note);
      expect(await scope.innerText()).toBe(originalScope);
      expect(await drawing.evaluate((ink) => getComputedStyle(ink).transform)).toBe("none");
      expect(await drawing.evaluate((ink) => getComputedStyle(ink.closest(".page") ?? ink).transform)).toBe("none");

      const end = await sheet.evaluate((score) => {
        score.scrollTo(score.scrollWidth, score.scrollHeight);
        const end = { x: score.scrollLeft, y: score.scrollTop };
        score.scrollTo(0, 0);
        return end;
      });
      const [head, fret] = await noteMarks(window);
      const pan = {
        x: Math.min(end.x, Math.max(12, Math.round(fret.x - viewport.x - viewport.width * 0.45))),
        y: Math.min(end.y, Math.max(12, Math.round(head.y - viewport.y - viewport.height * 0.15))),
      };
      expect(pan.x).toBeGreaterThan(0);
      expect(pan.y).toBeGreaterThan(0);
      await page.mouse.move(viewport.x + viewport.width / 2, viewport.y + viewport.height / 2);
      await page.mouse.wheel(pan.x, pan.y);
      await expect.poll(() => offset(sheet), { message: `Two-axis pan at ${percent}%` }).toEqual(pan);

      await clickLinkedInk(window, "staff");
      expect(await window.text()).toBe("Bar 8, beat 1, at D4: D4, sounds D3, string 4 fret 0, quarter");
      expect(await selection()).toEqual(originalSelection);

      // Reveal can move the staff caret. Click the TAB in the same panned viewport again.
      await sheet.evaluate((score, at) => score.scrollTo(at.x, at.y), pan);
      expect(await offset(sheet)).toEqual(pan);
      await clickLinkedInk(window, "tab");
      expect(await window.text()).toBe(note);
      expect(await selection()).toEqual(originalSelection);
      expect(await scope.innerText()).toBe(originalScope);
      await noOuterOverflow(page);

      await page.setViewportSize({ width: 1280, height: 800 });
      await window.togglePane("Inspector");
    }

    await window.press("1");
    const draft = page.locator(".caret.typing");
    expect(await draft.innerText()).toBe("1");

    await fixed.click();
    await window.settle();
    expect(await fixed.getAttribute("aria-pressed")).toBe("false");
    expect(await window.drawingWidth()).toBeLessThanOrEqual((await window.sheetClient()).width);
    expect((await offset(sheet)).x).toBe(0);
    expect(await draft.innerText()).toBe("1");
    expect(await window.text()).toBe(note);
    expect(await window.caretInSight()).toBe(true);
    expect(await scope.innerText()).toBe(originalScope);
    await window.press("Escape");
    expect(await draft.count()).toBe(0);
    expect(await window.text()).toBe(note);
    expect(await history()).toEqual(originalHistory);
    expect(calls).toEqual([]);
    await noOuterOverflow(page);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("the mounted editor rejects clicks on retired page widths at the same revision", async () => {
  const window = await desk.open({ width: 1280, height: 800, path: "test/chrome/slow.html" });
  const { page } = window;
  const finish = async (index: number) => {
    await page.waitForFunction((index) => Boolean(globalThis.window.layouts[index]), index);
    await page.evaluate((index) => globalThis.window.layouts[index]?.(), index);
    await window.settle();
  };
  try {
    await finish(0);
    await window.change("7");
    await finish(1);
    await window.press("ArrowRight");
    const changed = await window.change("5");
    await finish(2);
    expect(changed.page.score.revision).toBe("2");
    const caret = await window.text();
    expect(caret).toContain("beat 2, string 1");
    const [earlier] = await window.frets();
    expect(earlier?.text).toBe("7");

    await fixedWidth(page).click();
    await page.waitForFunction(() => globalThis.window.layouts.length === 4);
    await window.click(earlier);
    expect(await window.text()).toBe(caret);

    // Change back and forth while every earlier drawing is still in flight.
    await fixedWidth(page).click();
    await page.waitForFunction(() => globalThis.window.layouts.length === 5);
    expect(await fixedWidth(page).getAttribute("aria-pressed")).toBe("false");
    await fixedWidth(page).click();
    await page.waitForFunction(() => globalThis.window.layouts.length === 6);
    expect(await fixedWidth(page).getAttribute("aria-pressed")).toBe("true");
    await window.press(window.shortcuts.zoomIn);
    await finish(6);
    expect(await window.drawingRoom()).toBe(1600);
    const currentInk = await window.frets();
    expect(currentInk.map(({ text }) => text)).toEqual(["7", "5"]);
    for (const earlierLayout of [5, 3, 4]) await finish(earlierLayout);
    expect(await page.evaluate(() => globalThis.window.layouts.length)).toBe(7);
    expect(await window.frets()).toEqual(currentInk);
    await window.click(currentInk[0]);
    expect(await window.text()).toContain("beat 1, string 1");
    expect(await window.text()).toContain("string 1 fret 7");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a fitting fixed page and the restored unzoomed score both stay at the left edge", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page } = window;
  try {
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const fixed = fixedWidth(page);
    for (const pane of ["Editing palette", "Inspector"] as const) await window.togglePane(pane);
    expect(await window.drawingRoom()).toBe(1400);
    expect(await window.size()).toBe("100 %");

    await button(page, "Larger").focus();
    await window.press("Tab");
    expect(await fixed.evaluate((node) => node === document.activeElement && node.matches(":focus-visible"))).toBe(
      true,
    );
    await window.press("Space");
    expect(await fixed.getAttribute("aria-pressed")).toBe("true");
    expect(await window.drawingRoom()).toBe(1280);
    expect(await window.drawingWidth()).toBeLessThan((await window.sheetClient()).width);
    await sheet.evaluate((score) => score.scrollTo(180, 0));
    expect((await offset(sheet)).x).toBe(0);
    await window.press("Enter");
    expect(await fixed.getAttribute("aria-pressed")).toBe("false");
    expect(await window.drawingRoom()).toBe(1400);

    await page.setViewportSize({ width: 720, height: 480 });
    await window.settle();
    expect(await window.size()).toBe("100 %");
    for (const control of [
      fixed,
      button(page, "Play MIDI preview"),
      page.getByRole("textbox", { name: "Bar", exact: true }),
    ]) {
      expect(
        await control.evaluate((node) => {
          const { left, top, width, height } = node.getBoundingClientRect();
          return node.contains(document.elementFromPoint(left + width / 2, top + height / 2));
        }),
      ).toBe(true);
    }
    expect((await offset(sheet)).x).toBe(0);
    await sheet.focus();
    const entered = await window.change("7");
    expect(entered.page.score.revision).toBe("1");
    expect(await window.text()).toContain("string 1 fret 7");
    expect(await window.caretInSight()).toBe(true);
    await noOuterOverflow(page);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
