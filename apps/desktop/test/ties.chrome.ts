import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-ties-"));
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
const tie = (window: Window) => button(window, "Tie");
const arcs = (window: Window) => window.page.locator(".drawing svg path[data-tie]:visible");
const selection = (beat: 1 | 2, view = "tab") =>
  `Bar 1, beat ${beat}, ${view === "tab" ? "string 1" : "at E5"}: E5, sounds E4, string 1 fret 0, quarter`;
const tones = (page: Page) =>
  page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells.flatMap((cell) =>
    cell.kind === "notes" ? cell.notes : [],
  ) ?? [];

async function answer<T>(window: Window, call: string, activate: () => Promise<void>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === call && (action === undefined || request.action === action);
    }),
    activate(),
  ]);
  const { ok } = (await response.json()) as { ok?: T };
  if (!ok) throw new Error(`Missing response to ${call}.`);
  await window.settle();
  return { ok, request: response.request().postDataJSON() };
}

test("Tie writes one outgoing edit, retains both endpoint hit boxes and survives reopening", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.change("0");
    await window.press("ArrowRight");
    const { page: score } = await window.change("0");
    const [source, destination] = tones(score);
    if (!source || !destination) throw new Error("Missing the two open quarters.");

    const submissions: Intent[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const call = request.postDataJSON();
      if (call?.call === "submit") submissions.push(call.intent as Intent);
    });
    const frets = await window.frets();
    expect(frets.map(({ text }) => text)).toEqual(["0", "0"]);
    await window.click(frets[1]);
    expect(await window.text()).toBe(selection(2));
    expect(await tie(window).isDisabled()).toBe(true);
    await tie(window).evaluate((button: HTMLButtonElement) => button.click());
    await window.press("t");
    expect(submissions).toEqual([]);

    await window.click(frets[0]);
    expect(await window.text()).toBe(selection(1));
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await tie(window).isEnabled()).toBe(true);
    expect(await tie(window).getAttribute("title")).toBe("Tie (T)");
    expect(await tie(window).getAttribute("aria-pressed")).toBe("false");

    const barField = page.getByLabel("Bar", { exact: true });
    await barField.press("t");
    await window.settle();
    expect(submissions).toEqual([]);
    await window.click(frets[0]);
    await window.press("Shift+t", "Alt+t");
    expect(submissions).toEqual([]);

    const edit = { do: "setTie", from: source.note, to: destination.note, enabled: true };
    const first = await answer<Submitted>(window, "submit", () => tie(window).click());
    expect(first.ok.reply.result).toBe("done");
    expect(submissions).toEqual([
      expect.objectContaining({ expected: score.score.revision, action: { do: "edit", edits: [edit] } }),
    ]);
    const { tieCandidate, ...sourceTone } = source;
    expect(tieCandidate).toBe(destination.note);
    expect(tones(first.ok.page)).toStrictEqual([
      { ...sourceTone, tieTo: destination.note },
      { ...destination, tieFrom: source.note },
    ]);
    expect(await window.hasFocus()).toBe(true);
    expect(await window.text()).toBe(selection(1));
    expect(await tie(window).getAttribute("aria-pressed")).toBe("true");
    await arcs(window).first().waitFor();

    await window.change(window.shortcuts.undo);
    expect(await tie(window).getAttribute("aria-pressed")).toBe("false");
    expect(await arcs(window).count()).toBe(0);
    await window.change(window.shortcuts.redo);
    expect(await tie(window).getAttribute("aria-pressed")).toBe("true");
    await arcs(window).first().waitFor();

    await window.press(window.shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    await arcs(window).first().waitFor();
    expect(await arcs(window).count()).toBe(2);
    for (const view of ["staff", "tab"]) {
      const curve = arcs(window).and(page.locator(`[data-tie="${view}"]`));
      expect(await curve.evaluate((path: SVGPathElement) => path.getTotalLength()), view).toBeGreaterThan(0);
    }
    const heads = await window.heads();
    const zoomedFrets = await window.frets();
    expect(heads).toHaveLength(2);
    expect(zoomedFrets.map(({ text }) => text)).toEqual(["0", "0"]);
    const endpoints = [
      [heads[1], 2, "staff"],
      [heads[0], 1, "staff"],
      [zoomedFrets[1], 2, "tab"],
      [zoomedFrets[0], 1, "tab"],
    ] as const;
    for (const [box, beat, view] of endpoints) {
      await window.click(box);
      expect(await window.text()).toBe(selection(beat, view));
      expect(await window.boxes("selection")).toHaveLength(2);
      expect(await tie(window).getAttribute("aria-pressed")).toBe(String(beat === 1));
      expect(await tie(window).isEnabled()).toBe(beat === 1);
    }

    const cleared = await answer<Submitted>(window, "submit", () => window.press("t"));
    expect(cleared.ok.reply.result).toBe("done");
    expect((cleared.request.intent as Intent).action).toEqual({ do: "edit", edits: [{ ...edit, enabled: false }] });
    expect(tones(cleared.ok.page)).toEqual([source, destination]);
    expect(await window.text()).toBe(selection(1));
    expect(await arcs(window).count()).toBe(0);

    const beforeHold = submissions.length;
    try {
      const held = await answer<Submitted>(window, "submit", () => page.keyboard.down("t"));
      expect(held.ok.reply.result).toBe("done");
      await arcs(window).first().waitFor();
      await page.keyboard.down("t");
      await window.settle();
      expect(submissions).toHaveLength(beforeHold + 1);
      expect(await tie(window).getAttribute("aria-pressed")).toBe("true");
    } finally {
      await page.keyboard.up("t");
    }

    const { ok: saved } = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, "Save project").click(),
      "save",
    );
    if (saved.kind !== "saved") throw new Error("Missing saved project.");
    await button(window, `Project library, Project ${saved.project.id} · Saved`).click();
    await button(window, "Close project…").click();
    await window.settle();

    const fresh = await desk.open({ width: 1440, height: 900 });
    try {
      await button(fresh, "Project library, Unsaved score").click();
      const { ok: reopened } = await answer<ProjectResult>(
        fresh,
        "project",
        () => button(fresh, `Open Project ${saved.project.id}`).click(),
        "open",
      );
      if (reopened.kind !== "opened") throw new Error("Missing reopened project.");
      expect(reopened.page.canUndo).toBe(false);
      expect(reopened.page.score.session).not.toBe(first.ok.page.score.session);
      const [reopenedSource, reopenedDestination] = tones(reopened.page);
      if (!reopenedSource || !reopenedDestination) throw new Error("Missing the reopened quarters.");
      expect(reopenedSource).toMatchObject({ stop: { string: 1, fret: 0 }, tieTo: reopenedDestination.note });
      expect(reopenedDestination).toMatchObject({ stop: { string: 1, fret: 0 }, tieFrom: reopenedSource.note });
      expect(reopenedSource).not.toHaveProperty("tieFrom");
      expect(reopenedDestination).not.toHaveProperty("tieTo");
      await arcs(fresh).first().waitFor();
      expect(await arcs(fresh).count()).toBe(2);
      await fresh.click((await fresh.frets())[1]);
      expect(await fresh.text()).toBe(selection(2));
      await fresh.click((await fresh.heads())[0]);
      expect(await fresh.text()).toBe(selection(1, "staff"));
      expect(await tie(fresh).getAttribute("aria-pressed")).toBe("true");
      expect(await fresh.boxes("selection")).toHaveLength(2);
      expect(fresh.complaints).toEqual([]);
    } finally {
      await fresh.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
