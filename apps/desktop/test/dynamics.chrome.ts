import { randomUUID } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-dynamics-"));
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

const button = (window: Window, name: string) => window.page.getByRole("button", { name, exact: true });
const dynamics = (window: Window) => window.page.getByRole("group", { name: "Dynamics", exact: true });
const level = (window: Window, name: string) => dynamics(window).getByRole("button", { name, exact: true });

async function write(window: Window, activate: () => Promise<void>) {
  const [response] = await Promise.all([
    window.page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "submit",
    ),
    activate(),
  ]);
  const { ok } = (await response.json()) as { ok?: Submitted };
  if (!ok) throw new Error("Missing session reply for the palette action.");
  expect(ok.reply.result).toBe("done");
  await window.settle();
  const request = response.request();
  return { ...ok, intent: request.postDataJSON().intent as Intent, client: request.headers()["x-client"] };
}

function bar(page: Page, number: number, part: number) {
  const measure = page.score.measures.find((own) => own.number === number)?.measure;
  return page.score.parts[part - 1]?.staves[0]?.bars.find((bar) => bar.measure === measure);
}

const glyph = (window: Window, symbol: RegExp) => window.page.locator(".drawing svg text").filter({ hasText: symbol });

async function preview(window: Window, score: Page["score"], client: string | undefined) {
  if (!client) throw new Error("Missing session client for preview.");
  const answer = await window.page.request.post(new URL("/session", window.page.url()).href, {
    headers: { "x-client": client },
    data: { call: "preview", session: score.session, revision: score.revision, rate: 48_000 },
  });
  const result = (await answer.json()) as { ok?: Preview };
  if (!result.ok) throw new Error("Missing score preview.");
  return result.ok.holds.filter(({ key }) => key === 64).map(({ start, end, velocity }) => [start, end, velocity]);
}

test("the duo writes, replaces and clears a staff dynamic with each action undoable", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    await window.choose("guitarDuo");
    await button(window, "Go to track 2 bar 1").click();
    await window.settle();
    await window.click((await window.frets())[0]);
    const selection = await window.text();
    expect(selection).toContain("string 1 fret 0");
    expect(await window.boxes("selection")).toHaveLength(2);

    const quiet = level(window, "Pianississimo");
    const loud = level(window, "Fortississimo");
    expect(await quiet.isEnabled()).toBe(true);
    expect(await quiet.getAttribute("aria-pressed")).toBe("false");
    const { page, intent, client } = await write(window, () => quiet.click());
    const location = { staff: page.staff, measure: page.score.measures[0]?.measure, onset: "0" };
    expect(intent.action).toEqual({ do: "edit", edits: [{ do: "setDynamic", ...location, level: "ppp" }] });
    expect(await quiet.getAttribute("aria-pressed")).toBe("true");
    expect(await glyph(window, /^\uE52A$/).count()).toBe(1);
    expect(bar(page, 1, 1)?.dynamics).toBeUndefined();
    expect(bar(page, 1, 2)?.dynamics).toEqual([{ level: "ppp", onset: "0", voice: null }]);
    const quietPlan = await preview(window, page.score, client);
    expect(quietPlan.map((hold) => hold[2]).sort((a, b) => Number(a) - Number(b))).toEqual([16, 16, 80]);

    await window.click((await window.heads())[1]);
    expect(await quiet.getAttribute("aria-pressed")).toBe("false");
    expect(await glyph(window, /^\uE52A$/).count()).toBe(1);
    await window.click((await window.frets())[0]);
    const replacement = await write(window, () => loud.press("Enter"));
    expect(replacement.intent.action).toEqual({
      do: "edit",
      edits: [{ do: "setDynamic", ...location, level: "fff" }],
    });
    expect(await quiet.getAttribute("aria-pressed")).toBe("false");
    expect(await loud.getAttribute("aria-pressed")).toBe("true");
    expect(await glyph(window, /^\uE52A$/).count()).toBe(0);
    expect(await glyph(window, /^\uE530$/).count()).toBe(1);
    const loudPlan = await preview(window, replacement.page.score, client);
    expect(loudPlan.map((hold) => hold[2]).sort((a, b) => Number(a) - Number(b))).toEqual([80, 127, 127]);
    expect(loudPlan.map((hold) => hold.slice(0, 2)).sort()).toEqual(quietPlan.map((hold) => hold.slice(0, 2)).sort());
    const removal = await write(window, () => loud.press("Space"));
    expect(removal.intent.action).toEqual({ do: "edit", edits: [{ do: "removeDynamic", ...location }] });
    expect(await loud.getAttribute("aria-pressed")).toBe("false");
    expect(await glyph(window, /^\uE530$/).count()).toBe(0);
    expect(await window.hasFocus()).toBe(true);
    await window.change(window.shortcuts.undo);
    expect(await loud.getAttribute("aria-pressed")).toBe("true");
    await window.change(window.shortcuts.undo);
    expect(await quiet.getAttribute("aria-pressed")).toBe("true");
    await window.change(window.shortcuts.undo);
    expect(await quiet.getAttribute("aria-pressed")).toBe("false");
    await window.change(window.shortcuts.redo);
    expect(await quiet.getAttribute("aria-pressed")).toBe("true");
    expect(await window.text()).toBe(selection);
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("the palette keeps a written position through paste, a rest and a fresh project window", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page, shortcuts } = window;
  try {
    const piano = level(window, "Piano");
    const forte = level(window, "Forte");
    expect(await piano.isDisabled()).toBe(true);
    await window.press("0", "ArrowDown", "0");
    const source = await write(window, () => piano.click());
    expect(bar(source.page, 1, 1)?.voices[0]?.cells[0]).toMatchObject({
      kind: "notes",
      notes: [{ stop: { string: 1, fret: 0 } }, { stop: { string: 2, fret: 0 } }],
    });
    expect(await glyph(window, /^\uE520$/).count()).toBe(1);

    await window.press("1");
    expect(await piano.isDisabled()).toBe(true);
    await piano.evaluate((button: HTMLButtonElement) => button.click());
    expect(await page.locator(".caret.typing").textContent()).toBe("1");
    await window.press("Escape");
    expect(await piano.getAttribute("aria-pressed")).toBe("true");
    await window.press(shortcuts.selectAllBars);
    expect(await piano.isDisabled()).toBe(true);
    await window.press("Escape");
    expect(await piano.isEnabled()).toBe(true);

    await window.goTo(2);
    await window.change("3");
    await write(window, () => forte.click());
    await window.goTo(1);
    await window.change(shortcuts.copyBars);
    await window.goTo(2);
    await window.press(shortcuts.pasteBars);
    const replaced = await write(window, () => button(window, "Replace contents").click());
    expect(bar(replaced.page, 2, 1)?.dynamics).toEqual([{ level: "f", onset: "0", voice: null }]);
    expect(bar(replaced.page, 2, 1)?.voices[0]?.cells[0]).toMatchObject({
      kind: "notes",
      notes: [{ stop: { string: 1, fret: 0 } }, { stop: { string: 2, fret: 0 } }],
    });

    await window.change("r");
    expect(await glyph(window, /^\uE522$/).count()).toBe(0);
    expect(await forte.isDisabled()).toBe(true);
    const remove = (window: Window) => button(window, "Remove f in bar 2, start of bar");
    expect(await remove(window).isEnabled()).toBe(true);
    const removed = await write(window, () => remove(window).click());
    expect(bar(removed.page, 2, 1)?.dynamics).toBeUndefined();
    expect(bar(removed.page, 2, 1)?.voices[0]?.cells[0]?.kind).toBe("rest");
    const undo = await window.change(shortcuts.undo);
    expect(bar(undo.page, 2, 1)?.dynamics).toEqual([{ level: "f", onset: "0", voice: null }]);

    await button(window, "Save project").click();
    await page.getByRole("button", { name: /^Project library, Project 1 · Saved$/ }).click();
    await button(window, "Close project…").click();
    const fresh = await desk.open({ width: 1440, height: 900 });
    try {
      await fresh.page.getByRole("button", { name: /^Project library, Unsaved score/ }).click();
      const [response] = await Promise.all([
        fresh.page.waitForResponse(
          (response) =>
            new URL(response.url()).pathname === "/session" &&
            response.request().postDataJSON()?.call === "project" &&
            response.request().postDataJSON()?.action === "open",
        ),
        button(fresh, "Open Project 1").click(),
      ]);
      const { ok } = (await response.json()) as { ok?: ProjectResult };
      if (ok?.kind !== "opened") throw new Error("Missing reopened project.");
      expect(ok.page.canUndo).toBe(false);
      expect(bar(ok.page, 1, 1)?.dynamics).toEqual([{ level: "p", onset: "0", voice: null }]);
      expect(bar(ok.page, 2, 1)?.dynamics).toEqual([{ level: "f", onset: "0", voice: null }]);
      await fresh.goTo(2);
      expect(await remove(fresh).isEnabled()).toBe(true);
      expect(await level(fresh, "Forte").isDisabled()).toBe(true);
      expect(fresh.complaints).toEqual([]);
    } finally {
      await fresh.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a delayed stale dynamic reply cannot be reapplied by an Enter intended for the old score", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  let received = () => {};
  let release = () => {};
  const request = new Promise<void>((resolve) => {
    received = resolve;
  });
  const delay = new Promise<void>((resolve) => {
    release = resolve;
  });
  try {
    const initial = await window.change("0");
    const cell = bar(initial.page, 1, 1)?.voices[0]?.cells[0];
    const note = cell?.kind === "notes" ? cell.notes[0]?.note : undefined;
    if (!note) throw new Error("Missing the active guitar note.");
    const attempts: Intent[] = [];
    await page.route("**/session", async (route) => {
      const body = route.request().postDataJSON();
      const intent = body.intent as Intent | undefined;
      if (intent?.action.do !== "edit" || intent.action.edits[0]?.do !== "setDynamic") {
        await route.continue();
        return;
      }
      attempts.push(intent);
      if (attempts.length === 1) {
        const competing = await route.fetch({
          postData: JSON.stringify({
            ...body,
            intent: {
              ...intent,
              operation: randomUUID().replaceAll("-", ""),
              action: { do: "edit", edits: [{ do: "changeFret", note, stop: { string: 1, fret: 5 } }] },
            },
          }),
        });
        expect(((await competing.json()) as { ok?: Submitted }).ok?.reply.result).toBe("done");
        received();
        await delay;
      }
      await route.fulfill({ response: await route.fetch() });
    });
    const first = page.waitForResponse(
      (response) => response.request().postDataJSON()?.intent?.action?.edits?.[0]?.do === "setDynamic",
    );
    await level(window, "Pianississimo").click();
    await request;
    await page.keyboard.press("Enter");
    release();
    const response = await first;
    const { ok } = (await response.json()) as { ok?: Submitted };
    expect(ok?.reply.result).toBe("stale");
    await window.settle();
    expect(attempts).toHaveLength(1);
    expect(await level(window, "Pianississimo").getAttribute("aria-pressed")).toBe("false");
    expect(await window.text()).toContain("fret 5");
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await glyph(window, /^\uE52A$/).count()).toBe(0);
    const written = await write(window, () => level(window, "Fortississimo").click());
    expect(written.intent.expected).toBe(ok?.page.score.revision);
    expect(attempts).toHaveLength(2);
    expect(await glyph(window, /^\uE530$/).count()).toBe(1);
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await page.close();
  }
});

test("the written dynamics list keeps one accessible page mounted and removes the last exact position", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page, shortcuts } = window;
  try {
    await window.press("End");
    const placed = await window.change("0");
    const source = bar(placed.page, 1, 1);
    expect(source?.voices[0]?.cells.find(({ kind }) => kind === "notes")?.onset).toBe("3");
    await write(window, () => level(window, "Pianississimo").click());

    // The last mark and its history belong to Rust. The route adds written
    // positions before it to exercise the mounted page controls.
    const extra = [
      { onset: "0", voice: null, level: "mf" },
      { onset: "0", voice: 1, level: "f" },
      ...["1/8", "1/4", "3/8", "1/2", "5/8", "3/4", "7/8", "1", "9/8", "5/4", "11/8", "3/2", "13/8", "7/4"].map(
        (onset) => ({ onset, voice: null, level: "p" as const }),
      ),
    ] as const;
    const projectMarks = (snapshot: Page): Page => ({
      ...snapshot,
      score: {
        ...snapshot.score,
        parts: snapshot.score.parts.map((part) => ({
          ...part,
          staves: part.staves.map((staff) =>
            staff.staff === placed.page.staff
              ? {
                  ...staff,
                  bars: staff.bars.map((own) =>
                    own.measure === source?.measure ? { ...own, dynamics: [...extra, ...(own.dynamics ?? [])] } : own,
                  ),
                }
              : staff,
          ),
        })),
      },
    });
    let recordedRemovals = 0;
    await page.route("**/session", async (route) => {
      const body = route.request().postDataJSON();
      if (body.call === "submit") {
        const action = (body.intent as Intent).action;
        if (action.do === "edit" && action.edits[0]?.do === "removeDynamic") recordedRemovals += 1;
        const response = await route.fetch();
        const answer = (await response.json()) as { ok?: Submitted };
        return route.fulfill({
          response,
          json: answer.ok ? { ok: { ...answer.ok, page: projectMarks(answer.ok.page) } } : answer,
        });
      }
      if (body.call === "read") {
        const response = await route.fetch();
        const answer = (await response.json()) as { ok?: Page };
        return route.fulfill({ response, json: answer.ok ? { ok: projectMarks(answer.ok) } : answer });
      }
      await route.continue();
    });

    await window.change("Delete");
    const items = page.getByRole("list", { name: "Written dynamics in bar 1" }).getByRole("listitem");
    const pages = page.getByRole("group", { name: "Written dynamics pages" });
    const first = pages.getByRole("button", { name: "First dynamics page" });
    const previous = pages.getByRole("button", { name: "Previous dynamics page" });
    const next = pages.getByRole("button", { name: "Next dynamics page" });
    const last = pages.getByRole("button", { name: "Last dynamics page" });
    const status = pages.getByRole("status");
    const removeLast = button(window, "Remove ppp in bar 1, 3 quarter notes from start");
    const override = button(window, "Remove mf in bar 1, start of bar");
    expect(await items.count()).toBe(8);
    expect(await status.textContent()).toBe("1–8 of 17");
    expect(await first.isDisabled()).toBe(true);
    expect(await override.isDisabled()).toBe(true);
    expect(await override.getAttribute("aria-description")).toBe(
      "A voice-specific dynamic is written at this position",
    );
    expect(await items.nth(1).textContent()).toContain("f · Voice 1 · start of bar");

    await next.click();
    expect(await status.textContent()).toBe("9–16 of 17");
    await previous.click();
    expect(await status.textContent()).toBe("1–8 of 17");
    await last.press("Enter");
    expect(await last.evaluate((element) => document.activeElement === element)).toBe(true);
    expect(await last.isDisabled()).toBe(true);
    expect(await items.count()).toBe(1);
    expect(await status.textContent()).toBe("17–17 of 17");
    await first.click();
    expect(await status.textContent()).toBe("1–8 of 17");

    await last.click();
    const previousButton = await removeLast.elementHandle();
    await window.goTo(2);
    expect(await removeLast.count()).toBe(0);
    await previousButton?.evaluate((element: HTMLButtonElement) => element.click());
    expect(recordedRemovals).toBe(0);
    await window.goTo(1);
    expect(await status.textContent()).toBe("1–8 of 17");
    await last.click();
    expect(await removeLast.isEnabled()).toBe(true);

    const removed = await write(window, () => removeLast.press("Space"));
    expect(removed.intent.action).toEqual({
      do: "edit",
      edits: [{ do: "removeDynamic", staff: placed.page.staff, measure: source?.measure, onset: "3" }],
    });
    expect(recordedRemovals).toBe(1);
    expect(await items.count()).toBe(8);
    expect(await status.textContent()).toBe("9–16 of 16");
    expect(await removeLast.count()).toBe(0);
    expect(await window.hasFocus()).toBe(true);
    await window.change(shortcuts.undo);
    expect(await status.textContent()).toBe("17–17 of 17");
    expect(await removeLast.isEnabled()).toBe(true);
    expect(await items.count()).toBe(1);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
