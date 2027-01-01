import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Locator, Request, Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page, ProjectResult, SavedVersionComparison, SavedVersionList } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-saved-versions-"));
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
const panel = (window: Window) => window.page.getByRole("region", { name: "Saved versions", exact: true });
const compareButton = (window: Window) => button(window, "Compare Saves");
const libraryButton = (window: Window) => button(window, /^Project library,/u);
const opener = (window: Window) => button(window, "Saved versions");
const focusScore = (window: Window) => window.page.getByRole("application", { name: "Score", exact: true }).focus();
const option = (window: Window, side: "Before" | "After") =>
  panel(window).getByRole("combobox", { name: side, exact: true });
const command = (window: Window, key: string) => `${window.shortcuts.undo.split("+")[0]}+${key}`;
const focused = (control: ReturnType<typeof button>) => control.evaluate((node) => node === document.activeElement);
const tabs = (window: Window) => window.page.getByRole("tablist", { name: "Open scores", exact: true });
const activeId = (window: Window) => tabs(window).getByRole("tab", { selected: true }).getAttribute("data-document");

function matches(request: Request, call: string, action?: string): boolean {
  if (new URL(request.url()).pathname !== "/session") return false;
  const body = request.postDataJSON();
  return body?.call === call && (action === undefined || body.action === action);
}

async function answer<T>(response: Pick<Response, "json">): Promise<T> {
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  return result.ok;
}

function waitCall(window: Window, call: string, action?: string): Promise<Response> {
  return window.page.waitForResponse((response) => matches(response.request(), call, action));
}

async function send(window: Window, call: string, action: string | undefined, run: () => Promise<unknown>) {
  const [response] = await Promise.all([waitCall(window, call, action), run()]);
  return response;
}

function watch(window: Window) {
  const requests: Request[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session") requests.push(request);
  });
  return requests;
}

function hold() {
  let release = () => {};
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { wait, release };
}

async function scrollTo(scroller: Locator, target: "top" | "bottom", input: () => Promise<unknown>) {
  const observation = await scroller.evaluateHandle((element, target) => {
    const start = element.scrollTop;
    const state = { completed: false };
    const onEnd = (event: Event) => {
      const current = element.scrollTop;
      if (
        event.target === element &&
        current !== start &&
        (target === "top" ? current === 0 : Math.abs(current - (element.scrollHeight - element.clientHeight)) <= 1)
      ) {
        state.completed = true;
      }
    };
    element.addEventListener("scrollend", onEnd);
    return { state, release: () => element.removeEventListener("scrollend", onEnd) };
  }, target);
  try {
    await input();
    await expect.poll(() => observation.evaluate(({ state }) => state.completed), { timeout: 3000 }).toBe(true);
  } finally {
    try {
      await observation.evaluate(({ release }) => release());
    } finally {
      await observation.dispose();
    }
  }
}

async function showLibrary(window: Window) {
  if ((await libraryButton(window).getAttribute("aria-expanded")) !== "true") {
    await libraryButton(window).click();
  }
}

async function save(window: Window) {
  const response = await send(window, "project", "save", () => button(window, "Save project").click());
  const result = await answer<ProjectResult>(response);
  expect(result.kind).toBe("saved");
  if (result.kind !== "saved") throw new Error("Missing Save receipt.");
  await window.settle();
  return result;
}

async function refret(window: Window, from: string, to: string) {
  await window.click((await window.frets()).find(({ text }) => text === from));
  return window.change(to, "Enter");
}

async function twoSaves(window: Window) {
  const original = await window.change("0", "Enter");
  const first = await save(window);
  const edit = await refret(window, "0", "2");
  const latest = await save(window);
  expect(latest.project.id).toBe(first.project.id);
  expect(latest.version).not.toBe(first.version);
  expect(edit.page.score.revision).not.toBe(original.page.score.revision);
  return { first, latest, edit: edit.page };
}

async function openSavedVersions(window: Window) {
  await showLibrary(window);
  const response = await send(window, "project", "listVersions", () => opener(window).click());
  const list = await answer<SavedVersionList>(response);
  await option(window, "Before").waitFor();
  expect(await response.request().postDataJSON()).toEqual({
    call: "project",
    action: "listVersions",
    session: list.session,
    revision: list.revision,
  });
  return list;
}

async function compare(window: Window, before: string, after: string) {
  await option(window, "Before").selectOption(before);
  await option(window, "After").selectOption(after);
  const response = await send(window, "project", "compareVersions", () => compareButton(window).press("Enter"));
  const result = await answer<SavedVersionComparison>(response);
  await panel(window).getByRole("heading", { name: "Comparison", exact: true }).waitFor();
  return { result, request: response.request().postDataJSON() };
}

test("the saved comparison explains a Palm mute change with readable small text", async () => {
  const window = await desk.open();
  try {
    await window.change("3");
    const first = await save(window);
    await focusScore(window);
    const muted = await send(window, "submit", undefined, () => button(window, "Palm mute").click());
    const { ok: reply } = (await muted.json()) as { ok?: { page: Page } };
    expect(reply?.page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0]).toMatchObject({
      kind: "notes",
      notes: [{ palmMute: true }],
    });
    const technique = await save(window);
    await refret(window, "3", "5");
    const pitch = await save(window);
    await openSavedVersions(window);
    await compare(window, first.version, technique.version);
    const explanation = panel(window).getByText("Outside the displayed detail", { exact: true });
    expect(await explanation.isVisible()).toBe(true);
    const style = await explanation.evaluate((element) => {
      const row = element.closest('th[scope="row"]');
      if (!row) throw new Error("Missing comparison row heading.");
      const text = getComputedStyle(element);
      return { ink: text.color, paper: getComputedStyle(row).backgroundColor, size: Number.parseFloat(text.fontSize) };
    });
    expect(style.size).toBeGreaterThan(0);
    const luminance = (color: string) => {
      const rgb = color.match(/^rgb\((\d+), (\d+), (\d+)\)$/u);
      if (!rgb) throw new Error(`Expected an opaque computed color, got ${color}`);
      const red = Number(rgb[1]) / 255;
      const green = Number(rgb[2]) / 255;
      const blue = Number(rgb[3]) / 255;
      const linear = (value: number) => (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4);
      return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue);
    };
    const colors = [luminance(style.ink), luminance(style.paper)];
    expect.soft((Math.max(...colors) + 0.05) / (Math.min(...colors) + 0.05)).toBeGreaterThanOrEqual(4.5);
    await compare(window, technique.version, pitch.version);
    expect(await explanation.count()).toBe(0);
  } finally {
    await window.page.close();
  }
});

test("freshly reopened Saves compare the historical guitar note and preserve dirty authoring", async () => {
  let window = await desk.open({ width: 1280, height: 800 });
  try {
    await showLibrary(window);
    expect(await opener(window).count()).toBe(0);
    await libraryButton(window).press("Escape");
    await focusScore(window);
    const example = await twoSaves(window);
    await showLibrary(window);
    await send(window, "project", "closeProject", () => button(window, "Close project…").click());
    await window.settle();
    await window.page.close();
    window = await desk.open({ width: 1280, height: 800 });
    await showLibrary(window);
    const opened = await send(window, "project", "open", () =>
      button(window, `Open Project ${example.first.project.id}`).click(),
    );
    const load = await answer<Extract<ProjectResult, { kind: "opened" }>>(opened);
    expect(load).toMatchObject({ kind: "opened", page: { canUndo: false, canRedo: false } });
    expect(load.page.score.session).not.toBe(example.edit.score.session);
    await window.settle();
    expect((await window.frets()).map(({ text }) => text)).toEqual(["2"]);

    const requests = watch(window);
    const head = await openSavedVersions(window);
    expect(head).toMatchObject({
      head: example.latest.version,
      versions: [example.first.version, example.latest.version],
      cursor: null,
      nextCursor: null,
    });
    expect(
      await panel(window)
        .getByRole("heading", { name: "Saved versions" })
        .evaluate((node) => document.activeElement === node),
    ).toBe(true);
    await option(window, "Before").press("Home");
    await option(window, "Before").press("ArrowDown");
    await option(window, "After").press("End");
    expect(await option(window, "Before").inputValue()).toBe(example.first.version);
    expect(await option(window, "After").inputValue()).toBe(example.latest.version);
    expect(await option(window, "After").locator("option:checked").innerText()).toBe("Save 2 · Latest");
    await compareButton(window).focus();
    await window.page.keyboard.press(command(window, "s"));

    const checked = await compare(window, example.first.version, example.latest.version);
    expect(checked.request).toEqual({
      call: "project",
      action: "compareVersions",
      session: head.session,
      revision: head.revision,
      head: example.latest.version,
      before: example.first.version,
      after: example.latest.version,
    });
    expect(checked.result).toMatchObject({
      unchanged: false,
      scoreChanged: true,
      notes: { added: 0, removed: 0, changed: 1, omitted: 0 },
    });
    const details = panel(window).getByRole("table", { name: "Notes detail" });
    expect(await details.innerText()).toMatch(
      /Bar 1, voice 1[\s\S]*String 1, fret 0[\s\S]*Written E5[\s\S]*MIDI 64[\s\S]*String 1, fret 2[\s\S]*Written F♯5[\s\S]*MIDI 66/u,
    );
    expect(await option(window, "Before").evaluate((element) => getComputedStyle(element).appearance)).toBe("auto");
    const captures = process.env.TOO_LOUD_HISTORY_CAPTURES;
    if (captures) await window.page.screenshot({ path: join(captures, "history-wide.png") });
    expect(requests.filter((request) => matches(request, "submit") || matches(request, "project", "save"))).toEqual([]);

    await window.page.keyboard.press("Escape");
    await panel(window).waitFor({ state: "hidden" });
    expect(await focused(opener(window))).toBe(true);
    expect(await libraryButton(window).getAttribute("aria-expanded")).toBe("true");
    await window.page.keyboard.press("Escape");
    await window.page.getByRole("complementary", { name: "Inspector" }).getByRole("tab", { name: "Song" }).click();
    await button(window, "Edit song information").click();
    const draft = window.page.getByRole("dialog", { name: "Edit song information" });
    const title = draft.getByRole("textbox", { name: "Title" });
    await title.fill("Unapplied song title");
    await window.page.keyboard.press(command(window, "s"));
    expect(await title.inputValue()).toBe("Unapplied song title");
    expect(await window.page.locator(".save-project").isDisabled()).toBe(true);
    expect(requests.filter((request) => matches(request, "submit") || matches(request, "project", "save"))).toEqual([]);
    await draft.getByRole("button", { name: "Cancel", exact: true }).click();
    await focusScore(window);
    await refret(window, "2", "4");
    await refret(window, "4", "5");
    const undo = await window.change(window.shortcuts.undo);
    expect(undo.page).toMatchObject({ project: { dirty: true }, canUndo: true, canRedo: true });
    const caret = await window.text();
    const beforeInspection = requests.length;

    await window.page.setViewportSize({ width: 720, height: 480 });
    const dirtyHead = await openSavedVersions(window);
    expect(dirtyHead.revision).toBe(undo.page.score.revision);
    expect(dirtyHead.head).toBe(head.head);
    expect(await panel(window).getByText("Showing saved content. The current score has unsaved edits.").count()).toBe(
      1,
    );
    await compare(window, example.first.version, example.latest.version);
    await window.page.keyboard.press(command(window, "="));
    await expect.poll(() => window.size()).toBe("125 %");
    const clipped = await panel(window)
      .getByRole("table")
      .first()
      .evaluate((element) => {
        const library = element.closest(".project-panel");
        return library
          ? element.scrollWidth > library.clientWidth || library.scrollWidth > library.clientWidth + 1
          : true;
      });
    expect(clipped).toBe(false);
    if (captures) await window.page.screenshot({ path: join(captures, "history-compact-zoom.png") });

    const scroll = window.page.getByRole("region", { name: "Project library", exact: true });
    const offset = () => scroll.evaluate((element) => element.scrollTop);
    const scrollPosition = () =>
      panel(window)
        .getByRole("table", { name: "Notes detail" })
        .evaluate((element) => {
          const library = element.closest(".project-panel");
          if (!library) throw new Error("Missing the Project library scroll area.");
          const panel = library.getBoundingClientRect();
          const table = element.getBoundingClientRect();
          const end = library.scrollHeight - library.clientHeight;
          return {
            offset: library.scrollTop,
            end,
            atEnd: end > 0 && Math.abs(library.scrollTop - end) <= 1,
            allFactsVisible: table.top >= panel.top && table.bottom <= panel.bottom,
            panelTop: panel.top,
            panelBottom: panel.bottom,
            tableTop: table.top,
            tableBottom: table.bottom,
          };
        });
    // Reaching an offset can precede scrollend. Let each input finish before the next gesture.
    await scrollTo(scroll, "bottom", () => scroll.press("PageDown"));
    await expect.poll(scrollPosition).toMatchObject({ atEnd: true, allFactsVisible: true });
    const pageDown = await scrollPosition();
    if (captures) await window.page.screenshot({ path: join(captures, "history-compact-scrolled.png") });

    await scrollTo(scroll, "top", () => scroll.press("Home"));
    await expect.poll(offset).toBe(0);
    const home = await offset();
    await scroll.hover();
    await scrollTo(scroll, "bottom", () => window.page.mouse.wheel(0, 360));
    await expect.poll(scrollPosition).toMatchObject({ atEnd: true, allFactsVisible: true });
    const wheel = await scrollPosition();
    if (captures)
      await writeFile(
        join(captures, "history-compact-scroll.json"),
        JSON.stringify({ pageDown, home, wheel }, null, 2),
      );

    await button(window, "Close saved versions").click();
    expect(await focused(opener(window))).toBe(true);
    expect(await window.text()).toBe(caret);
    expect(await button(window, "Undo").isEnabled()).toBe(true);
    expect(await button(window, "Redo").isEnabled()).toBe(true);
    expect(
      requests
        .slice(beforeInspection)
        .filter((request) => matches(request, "submit") || matches(request, "project", "save")),
    ).toEqual([]);
    await window.page.keyboard.press("Escape");
    await focusScore(window);
    const redo = await window.change(window.shortcuts.redo);
    expect(redo.reply).toMatchObject({ result: "done", change: { kind: "redone" } });
    expect((await window.frets()).map(({ text }) => text)).toEqual(["5"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("both history dismissals bring the focused opener back into a long compact library", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  try {
    const { latest } = await twoSaves(window);
    await window.goTo(8);
    await window.page.route("**/session", async (route) => {
      if (!matches(route.request(), "project", "list")) return route.continue();
      return route.fulfill({
        json: { ok: { kind: "list", ids: Array.from({ length: 28 }, (_, index) => String(100 + index)) } },
      });
    });
    const requests = watch(window);
    const library = window.page.getByRole("region", { name: "Project library", exact: true });
    const sheet = window.page.getByRole("application", { name: "Score", exact: true });
    const caret = await window.text();
    const sheetPosition = () =>
      sheet.evaluate((node) => [node.scrollLeft, node.scrollTop, globalThis.scrollX, globalThis.scrollY]);
    const originalPosition = await sheetPosition();
    const visibleOpener = () =>
      opener(window).evaluate((node) => {
        const library = node.closest<HTMLElement>(".project-panel");
        if (!library) return false;
        const top = library.getBoundingClientRect().top + library.clientTop;
        const opener = node.getBoundingClientRect();
        return opener.top >= top && opener.bottom <= top + library.clientHeight;
      });

    for (const key of ["Escape", "Enter"]) {
      expect((await openSavedVersions(window)).head).toBe(latest.version);
      expect(await button(window, "Open Project 127").count()).toBe(1);
      expect(await visibleOpener()).toBe(true);
      await button(window, "Close saved versions").evaluate((node) => node.focus({ preventScroll: true }));
      const offset = await library.evaluate((node) => {
        node.scrollTop = 500;
        return node.scrollTop;
      });
      expect(offset).toBeGreaterThan(200);
      expect(await visibleOpener()).toBe(false);

      await window.page.keyboard.press(key);
      await panel(window).waitFor({ state: "hidden" });
      await expect.poll(visibleOpener).toBe(true);
      expect(await focused(opener(window))).toBe(true);
      expect(await libraryButton(window).getAttribute("aria-expanded")).toBe("true");
      expect(await library.evaluate((node) => node.scrollHeight > node.clientHeight)).toBe(true);
      expect(await sheetPosition()).toEqual(originalPosition);
      expect(await window.text()).toBe(caret);
      expect(await button(window, "Undo").isEnabled()).toBe(true);
      expect(await button(window, "Redo").isDisabled()).toBe(true);

      await window.page.keyboard.press("Tab");
      expect(await focused(button(window, "Open Project 100"))).toBe(true);
    }
    expect(requests.filter((request) => matches(request, "submit") || matches(request, "project", "save"))).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("a held real history read cannot reopen after A to B to A, and the newest panel waits for settlement", async () => {
  const window = await desk.open();
  const release = hold();
  try {
    const { latest, edit } = await twoSaves(window);
    const scratch = await answer<Page>(
      await send(window, "open", undefined, () => button(window, "New score").click()),
    );
    const a = edit.score.session;
    const b = scratch.score.session;
    await tabs(window).locator(`[data-document="${a}"]`).click();
    await showLibrary(window);
    const requests = watch(window);
    let held: SavedVersionList | undefined;
    await window.page.route("**/session", async (route) => {
      if (held || !matches(route.request(), "project", "listVersions")) return route.continue();
      const response = await route.fetch();
      held = await answer<SavedVersionList>(response);
      await release.wait;
      await route.fulfill({ response });
    });
    await opener(window).click();
    await expect.poll(() => held?.head).toBe(latest.version);

    await tabs(window).evaluate(
      (list, ids) => {
        for (const id of ids) list.querySelector<HTMLButtonElement>(`[data-document="${id}"]`)?.click();
      },
      [b, a],
    );
    await expect.poll(() => activeId(window)).toBe(a);
    await panel(window).waitFor({ state: "hidden" });
    await showLibrary(window);
    await opener(window).click();
    expect(requests.filter((request) => matches(request, "project", "listVersions"))).toHaveLength(1);
    const currentReply = window.page.waitForResponse((response) => {
      const historyCalls = requests.filter((request) => matches(request, "project", "listVersions"));
      return historyCalls.length === 2 && response.request() === historyCalls[1];
    });
    release.release();
    const list = await answer<SavedVersionList>(await currentReply);
    await option(window, "Before").waitFor();
    expect(list).toMatchObject({ session: a, revision: edit.score.revision, head: latest.version });
    expect(held).toEqual(list);
    expect(await focused(opener(window))).toBe(false);
    expect(window.complaints).toEqual([]);
  } finally {
    release.release();
    await window.page.close();
  }
});

test("a real duplicate Save replaces the head at the same revision and an ambiguous Save replay refreshes it", async () => {
  const window = await desk.open();
  const release = hold();
  try {
    const example = await twoSaves(window);
    await showLibrary(window);
    const requests = watch(window);
    let oldPage: SavedVersionList | undefined;
    let lostSave = false;
    let laterSave: string | undefined;
    await window.page.route("**/session", async (route) => {
      const request = route.request();
      if (!oldPage && matches(request, "project", "listVersions")) {
        const response = await route.fetch();
        oldPage = await answer<SavedVersionList>(response);
        await release.wait;
        return route.fulfill({ response });
      }
      if (lostSave && matches(request, "project", "save")) {
        lostSave = false;
        const response = await route.fetch();
        const actual = await answer<ProjectResult>(response);
        expect(actual.kind).toBe("saved");
        const newer = await window.page.request.post(request.url(), {
          headers: { "x-client": request.headers()["x-client"] ?? "" },
          data: { ...request.postDataJSON(), operation: "d".repeat(32) },
        });
        laterSave = (await answer<Extract<ProjectResult, { kind: "saved" }>>(newer)).version;
        return route.fulfill({ json: { ok: { kind: "invalid" } } });
      }
      return route.continue();
    });

    await opener(window).click();
    await expect.poll(() => oldPage?.head).toBe(example.latest.version);
    const duplicateResponse = await send(window, "project", "save", () => button(window, "Save project").click());
    const duplicate = await answer<Extract<ProjectResult, { kind: "saved" }>>(duplicateResponse);
    expect(duplicateResponse.request().postDataJSON().revision).toBe(oldPage?.revision);
    expect(duplicate.version).not.toBe(example.latest.version);
    expect(requests.filter((request) => matches(request, "project", "listVersions"))).toHaveLength(1);
    const fresh = window.page.waitForResponse((response) => {
      const lists = requests.filter((request) => matches(request, "project", "listVersions"));
      return lists.length === 2 && response.request() === lists[1];
    });
    release.release();
    expect(await answer<SavedVersionList>(await fresh)).toMatchObject({
      head: duplicate.version,
      versions: [example.first.version, example.latest.version, duplicate.version],
    });
    await option(window, "Before").waitFor();
    expect(await option(window, "Before").locator("option").allTextContents()).toContain("Save 3 · Latest");

    lostSave = true;
    const lost = await send(window, "project", "save", () => button(window, "Save project").click());
    await button(window, "Check Save result").waitFor();
    await panel(window).getByText("Saved versions are temporarily unavailable.").waitFor();
    expect(requests.filter((request) => matches(request, "project", "listVersions"))).toHaveLength(2);
    const [replay, refreshed] = await Promise.all([
      waitCall(window, "project", "save"),
      waitCall(window, "project", "listVersions"),
      button(window, "Check Save result").click(),
    ]);
    const result = await answer<Extract<ProjectResult, { kind: "saved" }>>(replay);
    expect(replay.request().postDataJSON()).toEqual(lost.request().postDataJSON());
    expect(result.version).not.toBe(laterSave);
    expect(await answer<SavedVersionList>(refreshed)).toMatchObject({
      head: laterSave,
      revision: example.edit.score.revision,
      versions: [example.first.version, example.latest.version, duplicate.version, result.version, laterSave],
    });
    await expect.poll(() => option(window, "Before").locator("option").allTextContents()).toContain("Save 5 · Latest");

    const comparison = await compare(window, example.latest.version, duplicate.version);
    expect(comparison.result.unchanged).toBe(true);
    expect(requests.filter((request) => matches(request, "submit"))).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    release.release();
    await window.page.close();
  }
});

test("late pair results drain without changing the new selection, and playback stays accessible", async () => {
  const window = await desk.open();
  const release = hold();
  try {
    const { first, latest, edit } = await twoSaves(window);
    await openSavedVersions(window);
    const requests = watch(window);
    let held: SavedVersionComparison | undefined;
    let malformed = false;
    await window.page.route("**/session", async (route) => {
      if (!matches(route.request(), "project", "compareVersions")) return route.continue();
      const response = await route.fetch();
      const actual = await answer<SavedVersionComparison>(response);
      if (!held) {
        held = actual;
        await release.wait;
        return route.fulfill({ response });
      }
      if (malformed) return route.fulfill({ json: { ok: { ...actual, head: first.version } } });
      return route.fulfill({ response });
    });
    await option(window, "Before").selectOption(first.version);
    await option(window, "After").selectOption(latest.version);
    await compareButton(window).press("Enter");
    await expect.poll(() => held?.before).toBe(first.version);

    await window.page.evaluate(() => {
      class OfflinePreview extends OfflineAudioContext {
        private phase: AudioContextState = "suspended";
        constructor() {
          super(1, 48_000, 48_000);
        }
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
    await send(window, "preview", undefined, () => button(window, "Play MIDI preview").click());
    const stop = button(window, "Stop MIDI preview");
    await stop.waitFor();
    expect(await stop.isEnabled()).toBe(true);
    await panel(window).getByText("Comparing Saves…").waitFor();

    for (const [before, after] of [
      [latest.version, latest.version],
      [first.version, first.version],
      [latest.version, first.version],
    ] as const) {
      await option(window, "Before").selectOption(before);
      await option(window, "After").selectOption(after);
      await compareButton(window).press("Enter");
    }
    const compareCalls = () => requests.filter((request) => matches(request, "project", "compareVersions"));
    expect(compareCalls()).toHaveLength(1);
    const newest = window.page.waitForResponse(
      (response) =>
        matches(response.request(), "project", "compareVersions") &&
        response.request().postDataJSON().before === latest.version,
    );
    release.release();
    const reversed = await answer<SavedVersionComparison>(await newest);
    expect(compareCalls()).toHaveLength(2);
    expect(reversed).toMatchObject({
      session: edit.score.session,
      revision: edit.score.revision,
      before: latest.version,
      after: first.version,
      notes: { sample: [{ before: { midi: 66 }, after: { midi: 64 } }] },
    });
    await panel(window).getByRole("table", { name: "Notes detail" }).waitFor();
    expect(await option(window, "Before").inputValue()).toBe(latest.version);
    expect(await option(window, "After").inputValue()).toBe(first.version);
    expect(await stop.isEnabled()).toBe(true);
    await stop.click();
    await button(window, "Play MIDI preview").waitFor();

    malformed = true;
    await send(window, "project", "compareVersions", () => compareButton(window).press("Enter"));
    await panel(window).getByRole("alert").getByText("Saved history sent an invalid reply.").waitFor();
    expect(await panel(window).getByRole("table").count()).toBe(0);
    await window.page.keyboard.press("Escape");
    await panel(window).waitFor({ state: "hidden" });
    await window.page.keyboard.press("Escape");
    await focusScore(window);
    const after = await refret(window, "2", "7");
    expect(after.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(window.complaints).toEqual([]);
  } finally {
    release.release();
    await window.page.close();
  }
});

test("reconciliation with a newer working revision keeps the Save unresolved and history retired", async () => {
  const window = await desk.open();
  try {
    const { latest, edit } = await twoSaves(window);
    const requests = watch(window);
    const list = await openSavedVersions(window);
    expect(list.head).toBe(latest.version);
    const note = edit.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells.find((cell) => cell.kind === "notes")
      ?.notes[0];
    if (!note) throw new Error("Missing the test note.");
    let laterRevision: string | undefined;
    await window.page.route("**/session", async (route) => {
      const request = route.request();
      if (laterRevision || !matches(request, "project", "save")) return route.continue();
      await answer<ProjectResult>(await route.fetch());
      const editResponse = await window.page.request.post(request.url(), {
        headers: { "x-client": request.headers()["x-client"] ?? "" },
        data: {
          call: "submit",
          page: {
            first: 1,
            count: 16,
            step: { base: "quarter", dots: 0, tuplet: null },
            staff: edit.staff,
            voice: edit.voice,
          },
          intent: {
            session: edit.score.session,
            expected: edit.score.revision,
            operation: "e".repeat(32),
            action: { do: "edit", edits: [{ do: "changeFret", note: note.note, stop: { string: 1, fret: 3 } }] },
          },
        },
      });
      const later = await answer<{ page: Page }>(editResponse);
      laterRevision = later.page.score.revision;
      return route.fulfill({ json: { ok: { kind: "invalid" } } });
    });
    const [lostSave, reconciliation] = await Promise.all([
      waitCall(window, "project", "save"),
      waitCall(window, "read"),
      button(window, "Save project").click(),
    ]);
    expect(laterRevision).not.toBe(edit.score.revision);
    expect((await answer<Page>(reconciliation)).score.revision).toBe(laterRevision);
    await button(window, "Check Save result").waitFor();
    await panel(window).getByText("Saved versions are temporarily unavailable.").waitFor();
    const refusal = await send(window, "project", "save", () => button(window, "Check Save result").click());
    expect(refusal.request().postDataJSON()).toEqual(lostSave.request().postDataJSON());
    expect(await refusal.json()).toMatchObject({ error: { reason: "staleRevision" } });
    await window.settle();
    expect(await button(window, "Check Save result").isEnabled()).toBe(true);
    await panel(window).getByText("Saved versions are temporarily unavailable.").waitFor();
    expect(await panel(window).getByRole("combobox").count()).toBe(0);
    expect(
      requests
        .filter((request) => matches(request, "project", "listVersions"))
        .map((request) => request.postDataJSON()),
    ).toEqual([{ call: "project", action: "listVersions", session: list.session, revision: list.revision }]);
    await window.page
      .getByRole("alert")
      .getByText(/Save result remains unknown/)
      .waitFor();
    expect(await window.text()).toContain("fret 2");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
