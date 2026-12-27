import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window as EditorWindow } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-rhythm-"));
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

const rhythmOf = (window: EditorWindow) => window.page.getByRole("group", { name: "Note length", exact: true });
const tool = (window: EditorWindow, name: string) => rhythmOf(window).getByRole("button", { name, exact: true });
const focusScore = (window: EditorWindow) =>
  window.page.getByRole("application", { name: "Score", exact: true }).focus();
const events = (page: Page, bar = 1) =>
  (page.score.parts[0]?.staves[0]?.bars[bar - 1]?.voices[0]?.cells ?? []).filter(({ kind }) => kind !== "space");
const notesIn = (page: Page, bar: number) =>
  events(page, bar).flatMap((cell) => (cell.kind === "notes" ? cell.notes : []));

async function call<T>(window: EditorWindow, name: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === name && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  const result = await answer<T>(response);
  await window.settle();
  return { response, result };
}

async function answer<T>(response: Pick<Response, "json">): Promise<T> {
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  return result.ok;
}

async function choose(window: EditorWindow, name: string) {
  await tool(window, name).click();
  await window.settle();
}

test("three eighth triplets reach the second beat of an empty guitar score", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const triplet = tool(window, "Triplet");
    await choose(window, "Eighth");
    expect(await triplet.count(), "the palette has a Triplet action").toBe(1);
    expect(await triplet.isEnabled()).toBe(true);
    await triplet.press("Space");
    await window.settle();
    expect(await triplet.getAttribute("aria-pressed")).toBe("true");
    expect(await triplet.evaluate((button) => button === document.activeElement)).toBe(true);
    expect(await rhythmOf(window).getAttribute("aria-description")).toBe("Current length: eighth triplet");
    expect(await page.getByRole("button", { name: "Undo", exact: true }).isDisabled()).toBe(true);
    await focusScore(window);

    const written = { base: "eighth", dots: 0, tuplet: { actual: 3, normal: 2 } };
    const exercise = [
      { fret: 3, onset: "0", next: "1 1/3" },
      { fret: 5, onset: "1/3", next: "1 2/3" },
      { fret: 7, onset: "2/3", next: "2" },
    ];
    let last: { client: string; score: Page["score"] } | undefined;
    for (const [index, { fret, onset, next }] of exercise.entries()) {
      const { result: entered, response } = await call<Submitted>(window, "submit", () => window.press(String(fret)));
      expect(entered.reply.result).toBe("done");
      expect(events(entered.page)[index]).toMatchObject({
        onset,
        value: written,
        notes: [{ stop: { string: 1, fret } }],
      });
      expect(await window.text()).toContain("eighth triplet");
      const client = response.request().headers()["x-client"];
      if (!client) throw new Error("Missing the window's preview session header.");
      last = { client, score: entered.page.score };
      await window.press("ArrowRight");
      expect(await window.text()).toBe(`Bar 1, beat ${next}, string 1: empty`);
    }

    await triplet.press("Enter");
    await window.settle();
    expect(await triplet.getAttribute("aria-pressed")).toBe("false");
    expect(await rhythmOf(window).getAttribute("aria-description")).toBe("Current length: eighth");
    expect(await window.text()).toBe("Bar 1, beat 2, string 1: empty");

    // At 120 quarters per minute and 48 kHz one quarter is 24,000 frames.
    // Use the real Rust preview plan without opening an output device.
    if (!last) throw new Error("Missing the score to preview.");
    const { session, revision } = last.score;
    const response = await page.request.post(new URL("/session", page.url()).href, {
      headers: { "x-client": last.client },
      data: { call: "preview", session, revision, rate: 48000 },
    });
    const plan = await answer<Preview>(response);
    expect(plan).toMatchObject({ session, revision, rate: 48000 });
    expect(plan.holds.map(({ key, start, end }) => [key, start, end])).toEqual([
      [67, 0, 8000],
      [69, 8000, 16000],
      [71, 16000, 24000],
    ]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("short bases use exact steps and a rest keeps its identity when resized", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const sixtyFourth = tool(window, "Sixty-fourth");
    const shortest = tool(window, "128th");
    const shorter = tool(window, "Shorter note length");
    const rest = tool(window, "Rest");
    await choose(window, "Sixty-fourth");
    expect(await sixtyFourth.getAttribute("aria-pressed")).toBe("true");
    expect(await shorter.isEnabled()).toBe(true);
    const first = await window.change("3");
    expect(events(first.page)).toMatchObject([{ onset: "0", value: { base: "sixtyFourth", dots: 0, tuplet: null } }]);
    await window.press("ArrowRight");
    expect(await window.text()).toBe("Bar 1, beat 1 1/16, string 1: empty");
    await window.press("-");
    expect(await shortest.getAttribute("aria-pressed")).toBe("true");
    expect(await sixtyFourth.getAttribute("aria-pressed")).toBe("false");
    expect(await shorter.isDisabled()).toBe(true);
    expect(await shorter.getAttribute("aria-description")).toBe("128th is the shortest base length");
    const second = await window.change("5");
    expect(events(second.page)[1]).toMatchObject({
      onset: "1/16",
      value: { base: "hundredTwentyEighth", dots: 0, tuplet: null },
    });
    await window.press("ArrowRight");
    expect(await window.text()).toBe("Bar 1, beat 1 3/32, string 1: empty");
    const { result: inserted } = await call<Submitted>(window, "submit", () => rest.click());
    const original = events(inserted.page)[2];
    expect(original).toMatchObject({
      kind: "rest",
      onset: "3/32",
      value: { base: "hundredTwentyEighth", dots: 0, tuplet: null },
    });
    expect(await rest.getAttribute("aria-pressed")).toBe("true");
    expect(await rest.isDisabled()).toBe(true);
    expect(await rest.getAttribute("title")).toContain("There is already a rest here");
    const enlarged = await window.change("+");
    expect(events(enlarged.page)[2]).toEqual({ ...original, value: { base: "sixtyFourth", dots: 0, tuplet: null } });
    await window.press("ArrowRight");
    expect(await window.text()).toBe("Bar 1, beat 1 5/32, string 1: empty");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

/** Comparison across copy and reopen, where Rust issues different session-local names. */
const rhythmIn = (page: Page, bar: number) =>
  events(page, bar).map((cell) => ({
    kind: cell.kind,
    onset: cell.onset,
    value: cell.value,
    notes:
      cell.kind === "notes"
        ? cell.notes.map(({ stop, midi, articulation, palmMute }) => ({ stop, midi, articulation, palmMute }))
        : [],
  }));

test("double-dot changes a marked chord once and keeps its value through copy and reopening", async () => {
  const window = await desk.open();
  const { page, shortcuts } = window;
  const button = (name: string | RegExp) => page.getByRole("button", { name, exact: true });
  try {
    await choose(window, "Eighth");
    await window.press("3", "ArrowDown", "5");
    await expect.poll(() => button("Palm mute").isEnabled()).toBe(true);
    await call<Submitted>(window, "submit", () => button("Palm mute").click());
    await window.press("ArrowUp");
    await expect.poll(() => button("Accent").isEnabled()).toBe(true);
    await call<Submitted>(window, "submit", () => button("Accent").click());
    await window.press("ArrowRight", "ArrowRight");
    const before = await window.change("7");
    const original = events(before.page)[0];
    if (original?.kind !== "notes") throw new Error("Missing the marked chord.");
    expect(original.notes).toMatchObject([
      { stop: { string: 1, fret: 3 }, articulation: "accent" },
      { stop: { string: 2, fret: 5 }, palmMute: true },
    ]);
    await window.press("Home");
    const double = tool(window, "Double-dotted");
    const writes: Intent[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const body = request.postDataJSON();
      if (body?.call === "submit") writes.push(body.intent);
    });
    const { result: dotted } = await call<Submitted>(window, "submit", () => double.press("Enter"));
    const value = { base: "eighth", dots: 2, tuplet: null };
    expect(dotted.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(writes.map(({ action }) => action)).toEqual([
      { do: "edit", edits: [{ do: "changeDuration", event: original.event, value }] },
    ]);
    expect(events(dotted.page)).toEqual([{ ...original, value }, events(before.page)[1]]);
    expect(await tool(window, "Dotted").getAttribute("aria-pressed")).toBe("false");
    expect(await double.getAttribute("aria-pressed")).toBe("true");
    expect(await window.text()).toContain("double-dotted eighth");
    await focusScore(window);
    await window.press("ArrowRight");
    expect(await window.text()).toBe("Bar 1, beat 1 7/8, string 1: empty");
    const undone = await window.change(shortcuts.undo);
    expect(events(undone.page)).toEqual(events(before.page));
    const redone = await window.change(shortcuts.redo);
    expect(events(redone.page)).toEqual(events(dotted.page));
    await window.press("Home");
    const { result: refused } = await call<Submitted>(window, "submit", () => tool(window, "Whole").click());
    expect(refused.reply).toMatchObject({ result: "refused", refusal: { reason: "overlap" } });
    expect(refused.page.score.revision).toBe(redone.page.score.revision);
    expect(events(refused.page)).toEqual(events(redone.page));
    expect(await window.message()).toContain("overlap the next note or rest");
    await window.press("ArrowRight");
    expect(await window.text()).toBe("Bar 1, beat 1 7/8, string 1: empty");
    expect(await rhythmOf(window).getAttribute("aria-description")).toBe("Current length: double-dotted eighth");

    const copied = await window.change(shortcuts.copyBars);
    expect(copied.reply).toMatchObject({ result: "done", change: { kind: "unchanged" } });
    await window.goTo(2);
    const pasted = await window.change(shortcuts.pasteBars);
    expect(pasted.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    const expected = rhythmIn(dotted.page, 1);
    expect(rhythmIn(pasted.page, 2)).toEqual(expected);
    expect(notesIn(pasted.page, 2).map(({ note }) => note)).not.toEqual(
      notesIn(pasted.page, 1).map(({ note }) => note),
    );
    expect(events((await window.change(shortcuts.undo)).page, 2)).toEqual([]);
    expect(rhythmIn((await window.change(shortcuts.redo)).page, 2)).toEqual(expected);

    const { result: saved } = await call<ProjectResult>(
      window,
      "project",
      () => button("Save project").click(),
      "save",
    );
    if (saved.kind !== "saved") throw new Error("Missing the saved rhythm project.");
    await button(/^Project library, Project \d+ · Saved$/).click();
    const { result: closed } = await call<ProjectResult>(
      window,
      "project",
      () => button("Close project…").click(),
      "closeProject",
    );
    expect(closed).toEqual({ kind: "closed", session: pasted.page.score.session });
    const blank = page.getByRole("tab", { name: "Guitar", selected: true, exact: true });
    await blank.waitFor();
    expect(await blank.getAttribute("data-document")).not.toBe(pasted.page.score.session);
    expect(await window.text()).toMatch(/Bar 1, beat 1, string 1: empty/);
    const reopened = await desk.open();
    try {
      const open = reopened.page.getByRole("button", { name: `Open Project ${saved.project.id}`, exact: true });
      await reopened.page.getByRole("button", { name: /^Project library,/ }).click();
      const { result } = await call<ProjectResult>(reopened, "project", () => open.click(), "open");
      if (result.kind !== "opened") throw new Error("The rhythm project did not reopen.");
      expect(result.page.score.session).not.toBe(pasted.page.score.session);
      expect(rhythmIn(result.page, 1)).toEqual(expected);
      expect(rhythmIn(result.page, 2)).toEqual(expected);
      expect(result.page.canUndo).toBe(false);
      expect(reopened.complaints).toEqual([]);
    } finally {
      await reopened.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
