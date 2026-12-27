import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Request, Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-document-tabs-"));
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
const list = (window: Window) => window.page.getByRole("tablist", { name: "Open scores", exact: true });
const tabs = (window: Window) => list(window).getByRole("tab");
const tab = (window: Window, id: string) => list(window).locator(`[data-document="${id}"]`);
const selected = (window: Window) => list(window).getByRole("tab", { selected: true });
const frets = async (window: Window) => (await window.frets()).map(({ text }) => text);
const command = (window: Window, key: string) => `${window.shortcuts.undo.split("+")[0]}+${key}`;
const focused = (target: ReturnType<typeof button>) => target.evaluate((node) => node === document.activeElement);

const sessionCall = (request: Request, call: string) =>
  new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === call;

async function value<T>(response: Response) {
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  return result.ok;
}

async function opened(window: Window, run: () => Promise<unknown>) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => sessionCall(response.request(), "open")),
    run(),
  ]);
  const page = await value<Page>(response);
  await tab(window, page.score.session).waitFor();
  expect(await selected(window).getAttribute("data-document")).toBe(page.score.session);
  return page;
}

async function activate(window: Window, id: string) {
  await tab(window, id).click();
  await window.settle();
  expect(await selected(window).getAttribute("data-document")).toBe(id);
}

async function expectSingleDrawing(window: Window) {
  expect(await window.page.locator(".sheet").count()).toBe(1);
  expect(await window.page.locator(".sheet .drawing > div").count()).toBe(1);
  expect(await window.page.locator(".sheet .caret").count()).toBe(1);
}

test("two live scores retain independent edits and Undo at the same revision", async () => {
  const window = await desk.open();
  try {
    const requests: Request[] = [];
    window.page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session") requests.push(request);
    });
    const first = await window.change("5", "Enter");
    expect(first.reply).toMatchObject({ result: "done", change: { kind: "edited" } });

    const add = button(window, "New score");
    expect(await add.count(), "the document strip needs a New score button").toBe(1);
    const firstId = first.page.score.session;
    expect(await selected(window).getAttribute("data-document")).toBe(firstId);
    expect(await selected(window).getAttribute("aria-current")).toBe("page");
    expect(await selected(window).getAttribute("aria-description")).toMatch(/unsaved|edited/i);
    const openedSecond = await opened(window, () => add.click());
    expect(await list(window).getByRole("tab", { name: "Guitar", exact: true }).count()).toBe(2);
    expect(await selected(window).getAttribute("aria-description")).toBeNull();

    const second = await window.change("7", "Enter");
    expect(second.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    const secondId = second.page.score.session;
    expect(secondId).toBe(openedSecond.score.session);
    expect(secondId).not.toBe(firstId);
    expect(second.page.score.revision).toBe(first.page.score.revision);
    expect(await tab(window, firstId).getAttribute("aria-current")).toBeNull();

    const beforeSwitch = requests.length;
    await activate(window, firstId);
    expect(requests.slice(beforeSwitch).map((request) => request.postDataJSON()?.call)).not.toContain("open");
    expect(await tab(window, firstId).getAttribute("title")).toBe("Guitar");
    expect(await frets(window)).toEqual(["5"]);
    expect(await window.hasFocus()).toBe(true);
    await expectSingleDrawing(window);
    const undone = await window.change(window.shortcuts.undo);
    expect(undone.page.score.session).toBe(firstId);
    expect(undone.reply).toMatchObject({ result: "done", change: { kind: "undone" } });
    expect(await frets(window)).toEqual([]);

    await activate(window, secondId);
    expect(await frets(window)).toEqual(["7"]);
    expect(await tab(window, secondId).getAttribute("aria-selected")).toBe("true");
    await activate(window, firstId);
    const redone = await window.change(window.shortcuts.redo);
    expect(redone.page.score.session).toBe(firstId);
    expect(await frets(window)).toEqual(["5"]);
    expect(requests.filter((request) => sessionCall(request, "open"))).toHaveLength(1);
    expect(requests.filter((request) => sessionCall(request, "submit"))).toHaveLength(4);
    expect(requests.filter((request) => sessionCall(request, "project"))).toEqual([]);
    const clients = await Promise.all(requests.map(async (request) => (await request.allHeaders())["x-client"]));
    expect(clients[0]).toMatch(/\w/u);
    expect(new Set(clients)).toEqual(new Set([clients[0]]));
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("seventeen live scores share one host and keep one active drawing while tabs scroll", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  try {
    const requests: Request[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session") requests.push(request);
    });

    const first = (await window.change("3")).page;
    const ids = [first.score.session];
    const add = button(window, "New score");
    for (let index = 1; index < 17; index++) {
      const next = await opened(window, () => add.click());
      ids.push(next.score.session);
    }
    await window.settle();
    expect(new Set(ids).size).toBe(17);
    expect(await tabs(window).count()).toBe(17);
    expect(await tabs(window).evaluateAll((nodes) => nodes.map((node) => node.getAttribute("data-document")))).toEqual(
      ids,
    );

    const last = (await window.change("7")).page;
    expect(last.score.session).toBe(ids[16]);
    const earlier = button(window, "Earlier tabs");
    const later = button(window, "Later tabs");
    await earlier.waitFor();
    await later.waitFor();
    await expect.poll(() => earlier.isEnabled()).toBe(true);
    await expect.poll(() => later.isDisabled()).toBe(true);
    await earlier.click();
    await expect.poll(() => later.isEnabled()).toBe(true);
    expect(await selected(window).getAttribute("data-document")).toBe(last.score.session);
    await later.click();
    await expect.poll(() => later.isDisabled()).toBe(true);
    expect(await selected(window).getAttribute("data-document")).toBe(last.score.session);

    const middleId = ids[8];
    if (!middleId) throw new Error("Missing the middle score");
    await activate(window, middleId);
    expect(await frets(window)).toEqual([]);
    const middle = (await window.change("5", "Enter")).page;
    expect(middle.score.session).toBe(middleId);
    expect(middle.score.revision).toBe(first.score.revision);

    for (const [id, fret] of [
      [first.score.session, "3"],
      [middleId, "5"],
      [last.score.session, "7"],
    ] as const) {
      await activate(window, id);
      expect(await frets(window)).toEqual([fret]);
      await expectSingleDrawing(window);
    }
    expect(
      await tabs(window).evaluateAll((nodes) =>
        nodes.filter((node) => (node as HTMLElement).tabIndex === 0).map((node) => node.getAttribute("data-document")),
      ),
    ).toHaveLength(1);
    expect(await selected(window).getAttribute("tabindex")).toBe("0");
    const documentTools = [
      page.getByRole("combobox", { name: "Open a score", exact: true }),
      ...["New score", "Save project", "Import score…", "Project library, Unsaved score"].map((name) =>
        button(window, name),
      ),
    ];
    for (const control of documentTools) {
      expect(
        await control.evaluate((node) => {
          const { x, y, width, height } = node.getBoundingClientRect();
          return node.contains(document.elementFromPoint(x + width / 2, y + height / 2));
        }),
        control.toString(),
      ).toBe(true);
    }
    expect(requests.filter((request) => sessionCall(request, "open"))).toHaveLength(16);
    expect(requests.filter((request) => sessionCall(request, "submit"))).toHaveLength(3);
    expect(requests.filter((request) => sessionCall(request, "project"))).toEqual([]);
    const clients = await Promise.all(requests.map(async (request) => (await request.allHeaders())["x-client"]));
    expect(clients[0]).toMatch(/\w/u);
    expect(new Set(clients)).toEqual(new Set([clients[0]]));
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("reorder, pointer cancellation and keyboard actions address the same duplicate-title tabs", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page } = window;
  try {
    const firstId = await selected(window).getAttribute("data-document");
    if (!firstId) throw new Error("The initial score has no session");
    const secondId = (await opened(window, () => page.keyboard.press(command(window, "n")))).score.session;
    const thirdId = (await opened(window, () => button(window, "New score").click())).score.session;
    const order = () => tabs(window).evaluateAll((nodes) => nodes.map((node) => node.getAttribute("data-document")));
    expect(await order()).toEqual([firstId, secondId, thirdId]);
    expect(await button(window, "Import score…").count()).toBe(1);
    expect(await button(window, /^Project library,/u).count()).toBe(1);
    await window.settle();
    await expectSingleDrawing(window);

    const drag = async (from: string, before: string, cancel: boolean) => {
      const source = tab(window, from);
      const target = await tab(window, before).boundingBox();
      const bounds = await source.boundingBox();
      if (!target || !bounds) throw new Error("Both tabs must be visible to drag");
      if (cancel) {
        await source.evaluate((node) => {
          node.addEventListener(
            "pointerdown",
            (event) => {
              node.setAttribute("data-test-pointer", String((event as PointerEvent).pointerId));
            },
            { once: true, capture: true },
          );
        });
      }
      await page.mouse.move(bounds.x + 12, bounds.y + bounds.height / 2);
      await page.mouse.down();
      const pointer = cancel ? await source.getAttribute("data-test-pointer") : undefined;
      if (pointer === null) throw new Error("The drag never reached the source tab");
      await page.mouse.move(target.x + target.width / 4, target.y + target.height / 2, { steps: 8 });
      if (pointer !== undefined) {
        await source.dispatchEvent("pointercancel", {
          pointerId: Number(pointer),
          pointerType: "mouse",
          bubbles: true,
        });
      }
      await page.mouse.up();
      await window.settle();
    };
    await drag(thirdId, firstId, true);
    expect(await order()).toEqual([firstId, secondId, thirdId]);
    expect(await selected(window).getAttribute("data-document")).toBe(thirdId);
    await drag(thirdId, firstId, false);
    expect(await order()).toEqual([thirdId, firstId, secondId]);
    expect(await selected(window).getAttribute("data-document")).toBe(thirdId);

    await tab(window, thirdId).focus();
    await window.press("End");
    expect(await focused(tab(window, secondId))).toBe(true);
    expect(await selected(window).getAttribute("data-document")).toBe(secondId);
    await window.press("ArrowLeft");
    expect(await focused(tab(window, firstId))).toBe(true);
    expect(await selected(window).getAttribute("data-document")).toBe(firstId);
    await window.press("Home", "Shift+F10");
    const menu = page.getByRole("menu");
    expect(await menu.getByRole("menuitem", { name: "Save", exact: true }).count()).toBe(1);
    expect(await menu.getByRole("menuitem", { name: "Close", exact: true }).count()).toBe(1);
    expect(await menu.getByRole("menuitem", { name: "Close all", exact: true }).count()).toBe(1);
    await window.press("Escape");
    expect(await menu.count()).toBe(0);
    expect(await focused(tab(window, thirdId))).toBe(true);

    await window.press("Control+Tab");
    expect(await selected(window).getAttribute("data-document")).toBe(firstId);
    await window.press("Control+Shift+Tab");
    expect(await selected(window).getAttribute("data-document")).toBe(thirdId);
    expect(await window.hasFocus()).toBe(true);
    await tab(window, thirdId).focus();
    await window.press("Shift+F10");
    const close = menu.getByRole("menuitem", { name: "Close", exact: true });
    await window.press("ArrowDown");
    expect(await focused(close)).toBe(true);
    await window.press("Enter");
    await tab(window, thirdId).waitFor({ state: "detached" });
    expect(await order()).toEqual([firstId, secondId]);
    expect(await selected(window).getAttribute("data-document")).toBe(firstId);
    await window.press(command(window, "w"));
    await tab(window, firstId).waitFor({ state: "detached" });
    expect(await order()).toEqual([secondId]);
    expect(await selected(window).getAttribute("data-document")).toBe(secondId);
    const blank = await opened(window, () => page.keyboard.press(command(window, "w")));
    await window.settle();
    expect(await order()).toEqual([blank.score.session]);
    expect(blank.score.session).not.toBe(secondId);
    expect(await frets(window)).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("returning to an electric score resumes a partial fret on its original string", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const electric = await opened(window, () => window.choose("electricGuitar9"));
    const electricId = electric.score.session;
    expect(await window.hasFocus()).toBe(true);
    const submits: Request[] = [];
    page.on("request", (request) => {
      if (sessionCall(request, "submit")) submits.push(request);
    });
    await window.press(...Array(8).fill("ArrowDown"), "2");
    const typing = page.locator(".caret.typing");
    expect(await typing.innerText()).toBe("2");
    expect(await window.text()).toMatch(/string 9/iu);
    expect(submits).toEqual([]);

    const guitar = await opened(window, () => button(window, "New score").click());
    expect(await typing.count()).toBe(0);
    expect(submits).toEqual([]);
    const ordinary = await window.change("7");
    expect(ordinary.page.score.session).toBe(guitar.score.session);

    await activate(window, electricId);
    expect(await window.hasFocus()).toBe(true);
    expect(await typing.innerText()).toBe("2");
    expect(await window.text()).toMatch(/string 9/iu);
    const completed = await window.change("4");
    expect(completed.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(completed.page.score.session).toBe(electricId);
    expect(await window.text()).toMatch(/string 9 fret 24/iu);
    expect(completed.page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0]).toMatchObject({
      kind: "notes",
      notes: [{ stop: { string: 9, fret: 24 }, midi: 49 }],
    });
    expect(submits.map((request) => request.postDataJSON()?.intent?.session)).toEqual([
      guitar.score.session,
      electricId,
    ]);

    await activate(window, guitar.score.session);
    expect(await typing.count()).toBe(0);
    expect(await frets(window)).toEqual(["7"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("zoom, layout, caret and pan return with the score while window controls stay shared", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    const riff = await opened(window, () => window.choose("longGuitar"));
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const fixed = button(window, "Fixed page width");
    const masterMute = button(window, "Mute preview");
    const masterLevel = page.getByRole("slider", { name: "Preview volume", exact: true });
    const trackMute = page.getByRole("button", { name: /^Mute track 1 \(/u });

    await window.togglePane("Inspector");
    expect(await window.paneToggle("Inspector").getAttribute("aria-pressed")).toBe("false");
    await trackMute.click();
    expect(await trackMute.getAttribute("aria-pressed")).toBe("true");
    await masterLevel.fill("42");
    await masterMute.click();
    await fixed.click();
    await window.press(...Array(3).fill(window.shortcuts.zoomIn));
    expect(await window.size()).toBe("200 %");
    expect(await fixed.getAttribute("aria-pressed")).toBe("true");
    await window.goTo(3);
    const caret = await window.text();
    const selection = await window.marks("selection");
    expect(caret).toContain("Bar 3,");
    const offset = () => sheet.evaluate(({ scrollLeft, scrollTop }) => [scrollLeft, scrollTop]);
    await sheet.evaluate((score) => score.scrollTo(91, 61));
    const pan = await offset();
    expect(pan[0]).toBeGreaterThan(0);
    expect(pan[1]).toBeGreaterThan(0);

    const other = await opened(window, () => button(window, "New score").click());
    await window.settle();
    expect(await window.size()).toBe("100 %");
    expect(await fixed.getAttribute("aria-pressed")).toBe("false");
    expect(await window.paneToggle("Inspector").getAttribute("aria-pressed")).toBe("false");
    expect(await masterMute.getAttribute("aria-pressed")).toBe("true");
    expect(await masterLevel.inputValue()).toBe("42");
    expect(await trackMute.getAttribute("aria-pressed")).toBe("false");
    await masterMute.click();
    await masterLevel.fill("63");
    await window.press(window.shortcuts.zoomIn);

    await activate(window, riff.score.session);
    await expect.poll(offset).toEqual(pan);
    expect(await window.size()).toBe("200 %");
    expect(await fixed.getAttribute("aria-pressed")).toBe("true");
    expect(await window.text()).toBe(caret);
    expect(await window.marks("selection")).toEqual(selection);
    expect(await trackMute.getAttribute("aria-pressed")).toBe("true");
    expect(await masterMute.getAttribute("aria-pressed")).toBe("false");
    expect(await masterLevel.inputValue()).toBe("63");
    await expectSingleDrawing(window);

    await activate(window, other.score.session);
    expect(await window.size()).toBe("125 %");
    expect(await fixed.getAttribute("aria-pressed")).toBe("false");
    expect(await offset()).toEqual([0, 0]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
