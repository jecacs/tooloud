import type { Locator } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Intent, Page, PageRequest } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk | undefined;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(async () => {
  await desk?.end();
});

function open(width: number, height: number) {
  if (!desk) throw new Error("Missing browser test window");
  return desk.open({ width, height });
}

const status = (window: Window) => window.page.getByRole("status", { name: "Bar action scope", exact: true });

async function checkScope(window: Window, width: number, label: string) {
  const target = status(window).locator(".bar-action-target");
  expect(await target.innerText()).toBe(label);
  await checkTextFit(target);
  expect(
    await window.page.evaluate(() => [innerWidth, document.documentElement.clientWidth, document.body.scrollWidth]),
  ).toEqual([width, width, width]);
}

async function checkTextFit(target: Locator) {
  expect(await target.isVisible()).toBe(true);
  const fit = await target.evaluate((element) => {
    const text = document.createRange();
    text.selectNodeContents(element);
    const ink = text.getBoundingClientRect();
    const box = element.getBoundingClientRect();
    const tolerance = 0.5;
    const clipped: string[] = [];
    for (let ancestor = element.parentElement; ancestor; ancestor = ancestor.parentElement) {
      const { overflowX, overflowY } = getComputedStyle(ancestor);
      const rect = ancestor.getBoundingClientRect();
      const left = rect.left + ancestor.clientLeft;
      const top = rect.top + ancestor.clientTop;
      if (
        (overflowX !== "visible" &&
          (ink.left < left - tolerance || ink.right > left + ancestor.clientWidth + tolerance)) ||
        (overflowY !== "visible" && (ink.top < top - tolerance || ink.bottom > top + ancestor.clientHeight + tolerance))
      ) {
        clipped.push(ancestor.className || ancestor.tagName);
      }
    }
    return {
      positive: ink.width > 0 && ink.height > 0,
      fitsBox: ink.left >= box.left - tolerance && ink.right <= box.right + tolerance,
      fitsViewport: ink.left >= 0 && ink.right <= innerWidth && ink.top >= 0 && ink.bottom <= innerHeight,
      unobscured: Array.from(text.getClientRects()).every(({ left, right, top, bottom }) => {
        const centerY = (top + bottom) / 2;
        return [left + 1, (left + right) / 2, right - 1].every((x) =>
          element.contains(document.elementFromPoint(x, centerY)),
        );
      }),
      widthOverflow: element.scrollWidth - element.clientWidth,
      heightOverflow: element.scrollHeight - element.clientHeight,
      clipped,
    };
  });
  expect(fit).toEqual({
    positive: true,
    fitsBox: true,
    fitsViewport: true,
    unobscured: true,
    widthOverflow: 0,
    heightOverflow: 0,
    clipped: [],
  });
}

function notesInFirstBar(page: Page) {
  const measure = page.score.measures.find(({ number }) => number === 1)?.measure;
  if (!measure) throw new Error("The first bar was not projected");
  return page.score.parts.map((part) => {
    const bar = part.staves[0]?.bars.find((bar) => bar.measure === measure);
    if (!bar) throw new Error("A guitar has no projected first bar");
    return bar.voices.flatMap(({ cells }) => cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])));
  });
}

test.each([
  [720, 480],
  [1280, 800],
  [1440, 900],
] as const)("shows the two-guitar bar action scope at %i × %i with Edit closed and open", async (width, height) => {
  const window = await open(width, height);
  const { page, shortcuts } = window;
  const [response] = await Promise.all([
    page.waitForResponse((response) => {
      const request = response.request();
      return (
        new URL(response.url()).pathname === "/session" &&
        request.postDataJSON()?.call === "open" &&
        request.postDataJSON()?.score === "guitarDuo"
      );
    }),
    window.choose("guitarDuo"),
  ]);
  const { ok: original } = (await response.json()) as { ok?: Page };
  if (!original) throw new Error("The two-guitar exercise did not open");
  const originalNotes = notesInFirstBar(original);
  expect(originalNotes.map((notes) => notes.length)).toEqual([1, 2]);

  const compact = width === 720;
  const tracks = page.locator(compact ? ".document-strip" : ".inspector");
  const guitar = tracks.getByRole("button", { name: "Select track 2", exact: true });
  await guitar.click();
  await window.settle();
  expect(await guitar.getAttribute("aria-pressed")).toBe("true");
  await window.goTo(2);

  const edit = page.getByRole("button", { name: "Edit", exact: true });
  const menu = page.getByRole("menu", { name: "Edit", exact: true });
  const sheet = page.getByRole("application", { name: "Score", exact: true });
  const caret = page.getByLabel("Bar", { exact: true });
  async function checkClosedAndOpen(label: string, selected: boolean) {
    const cut = menu.getByRole("menuitem", { name: selected ? "Cut on all tracks" : "Cut", exact: true });
    expect(await window.hasFocus()).toBe(true);
    expect(await edit.getAttribute("aria-expanded")).toBe("false");
    expect(await caret.inputValue()).toBe("2");
    expect(await window.text()).toMatch(/^Bar 2, beat 1,/);
    expect(await page.locator(".current-track").innerText()).toBe("Guitar 2 ·");
    if (compact) {
      expect(await page.locator(".inspector, .global-view").count()).toBe(0);
    }
    await checkScope(window, width, label);
    await edit.click();
    await cut.waitFor({ state: "visible" });
    if (!selected) {
      expect(await cut.getAttribute("aria-disabled")).toBe("true");
      const bars = menu.getByRole("menuitem", { name: "Cut bars on all tracks", exact: true });
      expect(await bars.isVisible()).toBe(true);
      expect(await bars.isEnabled()).toBe(true);
    }
    expect(await cut.evaluate((element) => document.activeElement === element)).toBe(true);
    expect(await caret.inputValue()).toBe("2");
    await checkScope(window, width, label);
    await page.keyboard.press("Escape");
    expect(await edit.evaluate((element) => document.activeElement === element)).toBe(true);
    await sheet.focus();
  }

  expect(await page.locator(".measure-selection").count()).toBe(0);
  await checkClosedAndOpen("Bar actions · Current bar 2 · All tracks", false);

  if (compact) await window.togglePane("Global view");
  await page.getByRole("button", { name: "Select bar 1 on all tracks", exact: true }).click();
  await window.settle();
  if (compact) await window.togglePane("Global view");
  await sheet.focus();
  expect(
    await page.locator(".measure-selection").evaluateAll((marks) => marks.map((mark) => mark.getAttribute("data-bar"))),
  ).toEqual(["1"]);
  await checkClosedAndOpen("Bar actions · Selected bar 1 · All tracks", true);

  const cutResult = await window.change(shortcuts.cutBars);
  expect(cutResult.reply.result).toBe("done");
  expect(cutResult.page.score.measureCount).toBe(20);
  expect(cutResult.page.clipboard?.count).toBe(1);
  expect(notesInFirstBar(cutResult.page)).toEqual([[], []]);
  expect(await status(window).innerText()).toContain("Cut 1 bar.");
  const undone = await window.change(shortcuts.undo);
  expect(undone.reply.result).toBe("done");
  expect(undone.page.score.measureCount).toBe(20);
  expect(notesInFirstBar(undone.page)).toEqual(originalNotes);
  expect(window.complaints).toEqual([]);
});

test.each([
  { mode: "caret", label: "Clear bar contents on all tracks", hint: [], attacks: [0, 0] },
  { mode: "beats", label: "Clear contents", hint: ["Delete"], attacks: [1, 2] },
  { mode: "bars", label: "Clear contents on all tracks", hint: ["Delete"], attacks: [0, 0] },
])("the Edit menu describes and clears exactly the $mode target", async ({ mode, label, hint, attacks }) => {
  const window = await open(1440, 900);
  const { page, shortcuts } = window;
  try {
    await window.choose("guitarDuo");
    // The opening guitar already has a note at 1.1. Put two more beside it.
    await window.press("ArrowRight", "4", "ArrowRight");
    const before = (await window.change("5")).page;
    expect(notesInFirstBar(before).map((notes) => notes.length)).toEqual([3, 2]);
    if (mode === "bars") {
      await page.getByRole("button", { name: "Select bar 1 on all tracks", exact: true }).click();
      await window.settle();
    } else {
      await window.press("ArrowLeft", "ArrowLeft");
      if (mode === "beats") await window.press("Shift+ArrowRight");
    }

    await page.getByRole("button", { name: "Edit", exact: true }).click();
    const clear = page.getByRole("menuitem", { name: /^Clear/ });
    expect(await clear.getAttribute("aria-label")).toBe(label);
    expect(await clear.locator("kbd").allInnerTexts()).toEqual(hint);
    const [response] = await Promise.all([
      page.waitForResponse(
        (reply) => new URL(reply.url()).pathname === "/session" && reply.request().postDataJSON()?.call === "submit",
      ),
      clear.click(),
    ]);
    await window.settle();
    const { intent } = response.request().postDataJSON() as { intent: Intent };
    expect(intent.action).toMatchObject(
      mode === "beats"
        ? { do: "beats", passage: { command: "clear", range: { from: { onset: "0" }, to: { onset: "1" } } } }
        : { do: "bars", command: "clear", from: { number: 1 }, to: { number: 1 } },
    );
    const { ok: changed } = (await response.json()) as { ok?: { page: Page } };
    if (!changed) throw new Error("Missing Clear response.");
    expect(notesInFirstBar(changed.page).map((notes) => notes.length)).toEqual(attacks);
    if (mode === "beats") {
      expect(notesInFirstBar(changed.page)).toEqual([notesInFirstBar(before)[0]?.slice(2), notesInFirstBar(before)[1]]);
    }
    await page.getByRole("application", { name: "Score" }).focus();
    const undone = await window.change(shortcuts.undo);
    expect(undone.reply).toMatchObject({ result: "done", change: { kind: "undone" } });
    expect(undone.page.score.parts).toEqual(before.score.parts);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("shows normalized single-track ranges across a page boundary and through the last bar", async () => {
  const width = 720;
  const window = await open(width, 480);
  await window.choose("longGuitar");
  await window.goTo(16);
  await checkScope(window, width, "Bar actions · Current bar 16 · 1 track");
  await window.press(window.shortcuts.extendBars.replace("Right", "Left"));
  await checkScope(window, width, "Bar actions · Selected bars 15–16 · 1 track");

  await window.press("Escape", window.shortcuts.extendBars);
  await checkScope(window, width, "Bar actions · Selected bars 16–17 · 1 track");
  expect(await window.page.locator(".measure-selection[data-bar='17']").count()).toBe(1);

  await window.press("Escape");
  await window.goTo(193);
  await window.press(window.shortcuts.extendToEnd);
  const last = "Bar actions · Selected bars 193–256 · 1 track";
  await checkScope(window, width, last);
  expect(await window.page.locator(".measure-selection[data-bar='256']").count()).toBe(1);
  await window.press(window.shortcuts.selectAllBars);
  expect(await status(window).innerText()).toContain("Select up to 64 bars.");
  await checkScope(window, width, last);
  expect(window.complaints).toEqual([]);
});

test("keeps recovery instructions and the selected bar readable after a Copy reply is lost", async () => {
  const width = 720;
  const window = await open(width, 480);
  const { page, shortcuts } = window;
  await window.choose("guitarDuo");
  await page.locator(".document-strip").getByRole("button", { name: "Select track 2", exact: true }).click();
  await window.settle();
  await window.goTo(2);
  await window.togglePane("Global view");
  await page.getByRole("button", { name: "Select bar 1 on all tracks", exact: true }).click();
  await window.settle();
  await window.togglePane("Global view");
  await page.getByRole("application", { name: "Score", exact: true }).focus();
  const scope = "Bar actions · Selected bar 1 · All tracks";
  await checkScope(window, width, scope);

  type BarCall =
    { call: "submit"; intent: Intent; page: PageRequest } | { call: "read"; session: string; page: PageRequest };
  const calls: BarCall[] = [];
  await page.route("**/session", async (route) => {
    const request = route.request().postDataJSON() as BarCall;
    if (request.call === "submit" || request.call === "read") calls.push(request);
    if (request.call === "submit" && calls.length === 1) {
      // The first request returns no usable receipt. Leave Rust's revision and clipboard untouched.
      await route.fulfill({ status: 200, json: { ok: null } });
      return;
    }
    await route.continue();
  });

  const notice = status(window).locator(".bar-notice");
  await window.press(shortcuts.copyBars);
  expect(calls.map(({ call }) => call)).toEqual(["submit", "read"]);
  const [submission, reconciliation] = calls;
  expect(submission).toMatchObject({ intent: { action: { command: "copy", from: { number: 1 }, to: { number: 1 } } } });
  expect(await notice.innerText()).toContain("The bar result is still unknown. Press Enter to retry the same action.");
  expect(await window.hasFocus()).toBe(true);
  await checkScope(window, width, scope);
  await checkTextFit(notice);

  await window.togglePane("Global view");
  expect(
    await page.locator("footer.bar").evaluate((footer) => {
      const { top } = footer.getBoundingClientRect();
      return [...document.querySelectorAll("header.bar, .document-strip, main, .global-view")].every(
        (region) => region.getBoundingClientRect().bottom <= top + 0.5,
      );
    }),
  ).toBe(true);
  await checkScope(window, width, scope);
  await checkTextFit(notice);
  await window.togglePane("Global view");

  await window.press(shortcuts.nextBar);
  expect(calls).toEqual([submission, reconciliation, reconciliation]);
  expect(await window.text()).toMatch(/^Bar 2, beat 1,/);
  expect(await window.hasFocus()).toBe(true);
  await checkScope(window, width, scope);

  await window.press("Enter");
  expect(calls).toEqual([submission, reconciliation, reconciliation, reconciliation, submission]);
  expect(await notice.innerText()).toContain("Copied 1 bar.");
  expect(await window.hasFocus()).toBe(true);
  await checkScope(window, width, scope);
  await checkTextFit(notice);
  expect(window.complaints).toEqual([]);
});
