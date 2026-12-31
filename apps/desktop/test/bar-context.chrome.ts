import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
const captures = process.env.TOO_LOUD_BAR_CONTEXT_PICTURES;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-bar-context-"));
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
const dialog = (window: Window) => window.page.locator(".bar-context-dialog[open]");
const action = (window: Window, name: string) => dialog(window).getByRole("button", { name, exact: true });
const field = (window: Window, name: string) => dialog(window).getByRole("combobox", { name, exact: true });
const measure = ({ score }: Page, number: number) => score.measures.find((item) => item.number === number);
function bar(page: Page, number: number, staff = page.staff) {
  const part = page.score.parts.flatMap(({ staves }) => staves).find((candidate) => candidate.staff === staff);
  const target = part?.bars.find((bar) => bar.measure === measure(page, number)?.measure);
  if (!target) throw new Error(`Missing bar ${number} on ${staff}.`);
  return target;
}
const tones = (page: Page, number: number) =>
  bar(page, number).voices.flatMap(({ cells }) => cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])));

async function answer<T>(window: Window, call: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === call && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  await window.settle();
  return { body: result.ok, request: response.request().postDataJSON() };
}

async function apply(window: Window, run = () => action(window, "Apply").click()) {
  const { body, request } = await answer<Submitted>(window, "submit", run);
  expect(body.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
  await expect.poll(() => dialog(window).count()).toBe(0);
  expect(await window.hasFocus()).toBe(true);
  return { ...body, request };
}

async function choose(window: Window, name: string, value: string) {
  await button(window, name).click();
  await field(window, name === "Key signature" ? "Written key" : name).selectOption(value);
}

async function screenshot(window: Window, name: string) {
  if (captures) await window.page.screenshot({ path: join(captures, `${name}.png`) });
}

// Read the Rust plan and stop before its held reply can reach audio output.
async function previewPlan(window: Window) {
  const { page } = window;
  await page.evaluate(() => {
    class Preparation {
      readonly sampleRate = 48000;
      state: AudioContextState = "suspended";
      async resume() {
        this.state = "running";
      }
      async close() {
        this.state = "closed";
      }
    }
    Object.defineProperty(globalThis, "AudioContext", { configurable: true, value: Preparation });
  });
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  let preview: Preview | undefined;
  await page.route("**/session", async (route) => {
    if (route.request().postDataJSON().call !== "preview") return route.continue();
    const response = await route.fetch();
    preview = ((await response.json()) as { ok?: Preview }).ok;
    await held;
    await route.fulfill({ response });
  });
  try {
    await button(window, "Play MIDI preview").click();
    await expect.poll(() => Boolean(preview)).toBe(true);
    for (const name of ["Clef", "Key signature", "Time signature"])
      expect(await button(window, name).isDisabled()).toBe(true);
    await button(window, "Stop MIDI preview").click();
    if (!preview) throw new Error("Missing practice plan.");
    return preview;
  } finally {
    release();
    await page.unrouteAll({ behavior: "wait" });
    await window.settle();
  }
}

test("changes meter with the compact chooser and rejects shortening through a written note", async () => {
  const window = await desk.open({ width: 980, height: 720 });
  const { page } = window;
  try {
    await window.change("3");
    await window.goTo(2);
    await window.change("5");
    await window.goTo(3);
    await window.press("ArrowRight", "ArrowRight", "ArrowRight");
    const { page: before } = await window.change("7");
    await window.goTo(1);
    await window.press("ArrowRight", "ArrowRight", "ArrowRight");
    expect(await window.text()).toMatch(/^Bar 1, beat 4,/);

    const sent: unknown[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit")
        sent.push(request.postDataJSON());
    });
    const opener = button(window, "Time signature");
    const meter = field(window, "Time signature");
    await expect.poll(() => opener.isEnabled()).toBe(true);
    await opener.press("Enter");
    expect(await meter.evaluate((element) => element === document.activeElement)).toBe(true);
    expect(await meter.inputValue()).toBe("4/4");
    expect(await action(window, "Apply").isDisabled()).toBe(true);
    await meter.selectOption("2/4");
    await window.press("Escape");
    expect(await opener.evaluate((element) => element === document.activeElement)).toBe(true);
    expect(await window.text()).toMatch(/^Bar 1, beat 4,/);
    expect(sent).toHaveLength(0);

    await opener.press("Enter");
    await meter.press("ArrowUp");
    expect(await meter.inputValue()).toBe("3/4");
    expect(await dialog(window).evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
    await screenshot(window, "meter-compact-980");
    await window.press("Tab");
    expect(await action(window, "Cancel").evaluate((element) => element === document.activeElement)).toBe(true);
    await window.press("Tab");
    const shortened = await apply(window, async () => {
      // Repeated key-downs from the same press may only create one submission.
      await page.keyboard.down("Enter");
      await page.keyboard.down("Enter");
      await page.keyboard.up("Enter");
    });
    expect(sent).toHaveLength(1);
    const target = measure(before, 1);
    expect(shortened.request.intent.action).toEqual({
      do: "edit",
      edits: [
        {
          do: "setMeter",
          staff: before.staff,
          at: { measure: target?.measure, number: 1 },
          meter: { beats: 3, unit: 4 },
        },
      ],
    });
    expect(shortened.page.stops[shortened.page.caret]).toMatchObject({
      measure: target?.measure,
      number: 1,
      onset: "2",
    });
    expect(await window.text()).toMatch(/^Bar 1, beat 3,/);
    expect(
      await page
        .locator(".drawing text")
        .filter({ hasText: /^\uE083$/u })
        .count(),
    ).toBeGreaterThan(0);

    await button(window, "Metronome").click();
    const simplePlan = await previewPlan(window);
    expect(simplePlan.holds.map(({ key, start }) => [key, start])).toEqual([
      [67, 0],
      [69, 72000],
      [71, 240000],
    ]);
    expect(simplePlan.practice?.beats?.[0]).toEqual([0, 24000, 48000]);
    expect(simplePlan.bars[0]).toEqual({ number: 1, start: 0, end: 72000 });

    await choose(window, "Time signature", "6/8");
    const compound = await apply(window);
    const compoundPlan = await previewPlan(window);
    expect(compoundPlan.holds).toEqual(simplePlan.holds);
    expect(compoundPlan.bars).toEqual(simplePlan.bars);
    expect(compoundPlan.practice?.beats?.[0]).toEqual([0, 36000]);
    expect(measure(compound.page, 1)).toMatchObject({ measure: target?.measure, meter: { beats: 6, unit: 8 } });
    expect(measure(compound.page, 2)).toEqual(measure(before, 2));
    for (const number of [1, 2, 3]) expect(tones(compound.page, number)).toEqual(tones(before, number));

    await window.goTo(3);
    await window.click((await window.frets()).find(({ text }) => text === "7"));
    const selected = await window.text();
    await choose(window, "Time signature", "2/4");
    const refusal = await answer<Submitted>(window, "submit", () => action(window, "Apply").click());
    expect(refusal.body.reply.result).toBe("refused");
    expect(refusal.body.page.score.revision).toBe(compound.page.score.revision);
    expect(refusal.body.page.lastOperation).toBe(compound.page.lastOperation);
    expect(await dialog(window).getByRole("alert").innerText()).toMatch(/fit|shorten|beyond|measure|bar/i);
    await action(window, "Cancel").click();
    expect(await window.text()).toBe(selected);
    expect(await window.boxes("selection")).toHaveLength(2);
    const undone = await window.change(window.shortcuts.undo);
    expect(measure(undone.page, 1)?.meter).toEqual({ beats: 3, unit: 4 });
    expect(tones(undone.page, 3)).toEqual(tones(before, 3));
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("can cancel the Host's meter refusal after an empty Redo, save the note, and reopen it", async () => {
  let window = await desk.open();
  try {
    await window.press("End");
    const { page: written } = await window.change("0");
    expect(await window.text()).toMatch(/^Bar 1, beat 4,/);
    const redo = await window.change(window.shortcuts.redo);
    expect(redo.reply).toMatchObject({ result: "refused", refusal: { message: "There is nothing to redo." } });
    expect(redo.page).not.toHaveProperty("clipboard");
    expect(redo.page.score.revision).toBe(written.score.revision);
    const before = await window.text();

    await choose(window, "Time signature", "2/4");
    const { body: denied } = await answer<Submitted>(window, "submit", () => action(window, "Apply").click());
    if (denied.reply.result !== "refused") throw new Error("Missing Host refusal.");
    expect(denied.reply.refusal.reason).toBe("measureOverflow");
    expect(await dialog(window).getByRole("alert").innerText()).toBe(denied.reply.refusal.message);
    expect(denied.page).toMatchObject({
      score: written.score,
      lastOperation: written.lastOperation,
      staff: written.staff,
      voice: written.voice,
      scratchDirty: true,
      canUndo: true,
      canRedo: false,
    });
    expect(await action(window, "Check edit result").count()).toBe(0);
    await action(window, "Cancel").click();
    expect(await dialog(window).count()).toBe(0);
    expect(await window.text()).toBe(before);

    const { body: saved } = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, "Save project").click(),
      "save",
    );
    if (saved.kind !== "saved") throw new Error("Missing saved project.");
    expect(saved.project.dirty).toBe(false);
    await button(window, /^Project library,/u).click();
    const { body: closed } = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, "Close project…").click(),
      "closeProject",
    );
    expect(closed).toMatchObject({ kind: "closed", session: written.score.session });
    expect(window.complaints).toEqual([]);
    await window.page.close();

    window = await desk.open();
    await button(window, "Project library, Unsaved score").click();
    const { body: reopened } = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, `Open Project ${saved.project.id}`).click(),
      "open",
    );
    if (reopened.kind !== "opened") throw new Error("Missing reopened project.");
    expect(reopened.id).toBe(saved.project.id);
    expect(reopened.page.score.session).not.toBe(written.score.session);
    expect(measure(reopened.page, 1)?.meter).toEqual({ beats: 4, unit: 4 });
    expect(
      bar(reopened.page, 1).voices.flatMap(({ cells }) => cells.filter(({ kind }) => kind === "notes")),
    ).toMatchObject([{ onset: "3", notes: [{ midi: 64, stop: { string: 1, fret: 0 } }] }]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("prints a cancellation natural across two visible bars and keeps linked selection through a clef change and reopen", async () => {
  let window = await desk.open({ width: 1440, height: 900 });
  const accidental = (glyph: string) =>
    window.page.locator(".drawing text").filter({ hasText: new RegExp(`^${glyph}$`, "u") });
  try {
    const { page: before } = await window.change("3");
    await window.goTo(2);
    const { page: both } = await window.change("5");
    await window.click((await window.frets()).find(({ text }) => text === "3"));
    await choose(window, "Key signature", "1");
    expect(await action(window, "Apply").isDisabled()).toBe(true);
    await action(window, "Cancel").click();
    await choose(window, "Key signature", "0");
    await apply(window);
    await choose(window, "Key signature", "1");
    expect(
      await dialog(window)
        .getByText(/next written key change/u)
        .isVisible(),
    ).toBe(true);
    await screenshot(window, "key-wide-1440");
    const gMajor = await apply(window);
    expect(bar(gMajor.page, 1)).toMatchObject({ writtenKey: 1, explicitKey: true });
    expect(bar(gMajor.page, 2).writtenKey).toBe(1);
    expect(await accidental("\uE262").count()).toBeGreaterThan(0);
    expect(await accidental("\uE261").count()).toBe(0);

    await window.click((await window.frets()).find(({ text }) => text === "5"));
    await choose(window, "Key signature", "0");
    const neutral = await apply(window);
    expect(bar(neutral.page, 2)).toMatchObject({ writtenKey: 0, explicitKey: true, inheritedKey: 1 });
    expect(await accidental("\uE262").count()).toBeGreaterThan(0);
    const natural = accidental("\uE261");
    await expect.poll(() => natural.count()).toBe(1);
    const box = await natural.boundingBox();
    const [g, a] = await Promise.all([window.headOf("3"), window.headOf("5")]);
    if (!box || !g || !a) throw new Error("Missing the cancellation and linked note ink.");
    const firstSharp = await accidental("\uE262").first().boundingBox();
    if (!firstSharp) throw new Error("Missing the opening key signature.");
    expect(firstSharp.x + firstSharp.width).toBeLessThan(g.x);
    expect(box.x).toBeGreaterThan(g.x);
    expect(box.x + box.width).toBeLessThan(a.x);
    await screenshot(window, "key-cancellation-wide-1440");

    await choose(window, "Key signature", "inherit");
    const inherited = await apply(window);
    expect(bar(inherited.page, 2).writtenKey).toBe(1);
    expect(bar(inherited.page, 2).explicitKey).toBeUndefined();
    expect(await natural.count()).toBe(0);
    const restored = await window.change(window.shortcuts.undo);
    expect(bar(restored.page, 2)).toMatchObject({ writtenKey: 0, explicitKey: true });

    await window.click(await window.headOf("5"));
    const selected = await window.text();
    expect(await button(window, "Staff input").getAttribute("aria-pressed")).toBe("true");
    await choose(window, "Clef", "alto");
    const clef = await apply(window);
    expect(bar(clef.page, 2)).toMatchObject({ clef: "alto", explicitClef: true, inheritedClef: "trebleOctaveDown" });
    expect(tones(clef.page, 1)).toEqual(tones(before, 1));
    expect(tones(clef.page, 2)).toEqual(tones(both, 2));
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await window.text()).toBe(selected);
    const moved = await window.headOf("5");
    if (!moved) throw new Error("Missing moved notehead.");
    expect(Math.abs(moved.y - a.y)).toBeGreaterThan(3);
    await window.click(moved);
    expect(await window.boxes("selection")).toHaveLength(2);

    const { body: saved } = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, "Save project").click(),
      "save",
    );
    if (saved.kind !== "saved") throw new Error("Missing saved project.");
    await button(window, /^Project library,/u).click();
    await answer(window, "project", () => button(window, "Close project…").click(), "closeProject");
    await window.page.close();
    window = await desk.open({ width: 1440, height: 900 });
    await button(window, "Project library, Unsaved score").click();
    const { body: reopened } = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, `Open Project ${saved.project.id}`).click(),
      "open",
    );
    if (reopened.kind !== "opened") throw new Error("Missing reopened project.");
    expect(reopened.page.score.session).not.toBe(clef.page.score.session);
    expect(bar(reopened.page, 1).writtenKey).toBe(1);
    expect(bar(reopened.page, 2)).toMatchObject({ writtenKey: 0, clef: "alto", explicitKey: true, explicitClef: true });
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("holds the original electric guitar target while the edit result is unknown", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    await window.choose("electricGuitar7");
    const { page: source } = await window.change("3");
    const { body: other } = await answer<Page>(window, "open", () => button(window, "New score").click());
    const tab = (owner: Page) => page.locator(`[role="tab"][data-document="${owner.score.session}"]`);
    await tab(source).click();
    await window.settle();
    const opener = button(window, "Clef");
    await opener.press("Enter");
    await field(window, "Clef").selectOption("bassOctaveDown");
    await tab(other).evaluate((element: HTMLButtonElement) => element.click());
    expect(await tab(source).getAttribute("aria-selected")).toBe("true");
    const requests: unknown[] = [];
    let hide = true;
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request?.intent?.action?.edits?.[0]?.do === "setClef") {
        requests.push(request);
        const response = await route.fetch();
        if (hide) await route.fulfill({ response, json: { ok: null } });
        else await route.fulfill({ response });
      } else if (hide && requests.length > 0 && request.call === "read") {
        const response = await route.fetch();
        await route.fulfill({ response, json: { ok: null } });
      } else {
        await route.continue();
      }
    });
    try {
      await action(window, "Apply").click();
      const check = action(window, "Check edit result");
      await expect.poll(() => check.isEnabled()).toBe(true);
      expect(requests.length).toBeGreaterThan(0);
      expect(await field(window, "Clef").isDisabled()).toBe(true);
      expect(await action(window, "Cancel").isDisabled()).toBe(true);
      await page.keyboard.press("Escape");
      await tab(other).evaluate((element: HTMLButtonElement) => element.click());
      expect(await dialog(window).count()).toBe(1);
      expect(await tab(source).getAttribute("aria-selected")).toBe("true");
      expect(
        await window.page
          .locator(".drawing text")
          .filter({ hasText: /^\uE064$/u })
          .count(),
      ).toBe(0);

      hide = false;
      const verified = await apply(window, () => check.click());
      expect(requests.length).toBeGreaterThan(1);
      expect(requests.every((request) => JSON.stringify(request) === JSON.stringify(requests[0]))).toBe(true);
      expect(bar(verified.page, 1).clef).toBe("bassOctaveDown");
      expect(tones(verified.page, 1)).toEqual(tones(source, 1));
      expect(await window.boxes("selection")).toHaveLength(2);
      expect(
        await window.page
          .locator(".drawing text")
          .filter({ hasText: /^\uE064$/u })
          .count(),
      ).toBeGreaterThan(0);
    } finally {
      await page.unrouteAll({ behavior: "wait" });
    }
    const undone = await window.change(window.shortcuts.undo);
    expect(bar(undone.page, 1).clef).toBe("trebleOctaveDown");
    await tab(other).click();
    await window.settle();
    expect(await tab(other).getAttribute("aria-selected")).toBe("true");
    await opener.click();
    expect(await field(window, "Clef").inputValue()).toBe("trebleOctaveDown");
    await action(window, "Cancel").click();
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("uses the active voice and track across a page boundary and disables edits for a selected range", async () => {
  const window = await desk.open({ width: 1440, height: 900, scale: 2 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await button(window, "Go to track 2 bar 16").click();
    await window.settle();
    await answer<Submitted>(window, "submit", () => button(window, "Voice 2").press("Space"));
    await window.change("7");
    const before = await window.text();
    expect(before).toMatch(/^Bar 16,/);
    await choose(window, "Key signature", "-2");
    expect(await dialog(window).getByText("Bar 16 · Guitar 2", { exact: true }).isVisible()).toBe(true);
    const changed = await apply(window);
    const otherStaff = changed.page.score.parts[0]?.staves[0]?.staff;
    if (!otherStaff) throw new Error("Missing first track.");
    expect(changed.page.voice).toBe(2);
    expect(bar(changed.page, 16)).toMatchObject({ writtenKey: -2, explicitKey: true });
    expect(bar(changed.page, 16, otherStaff).writtenKey).toBe(1);
    expect(await window.text()).toBe(before);
    expect(await window.boxes("selection")).toHaveLength(2);
    const { body: next } = await answer<Page>(window, "read", () => window.goTo(17));
    expect(next.staff).toBe(changed.page.staff);
    expect(bar(next, 17)).toMatchObject({ writtenKey: -2 });
    expect(bar(next, 17).explicitKey).toBeUndefined();
    await button(window, "Key signature").click();
    expect(await field(window, "Written key").inputValue()).toBe("-2");
    expect(await field(window, "Written key").locator('option[value="inherit"]').count()).toBe(0);
    await window.press("Escape");

    await button(window, "Select bar 17 on all tracks").click();
    await window.settle();
    for (const name of ["Clef", "Key signature", "Time signature"])
      expect(await button(window, name).isDisabled()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("keeps unavailable signatures and a covered caret out of the chooser", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    await page.route("**/session", async (route) => {
      if (route.request().postDataJSON().call !== "open") return route.continue();
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok?: Page };
      if (!ok) throw new Error("Missing opened score.");
      // Exercise the Host's tempo-restricted 4/4 eligibility on a real mounted page.
      const parts = ok.score.parts.map((part) => ({
        ...part,
        staves: part.staves.map((staff) => ({
          ...staff,
          bars: staff.bars.map((bar) => ({ ...bar, meterEdit: "equalLength" })),
        })),
      }));
      await route.fulfill({ response, json: { ok: { ...ok, score: { ...ok.score, parts } } } });
    });
    try {
      await window.choose("guitar");
      await window.settle();
    } finally {
      await page.unrouteAll({ behavior: "wait" });
    }
    const meter = button(window, "Time signature");
    const key = button(window, "Key signature");
    const clef = button(window, "Clef");
    expect(await meter.isDisabled()).toBe(true);
    await expect.poll(() => key.isEnabled()).toBe(true);
    expect(await clef.isEnabled()).toBe(true);
    const caret = await window.text();
    const sheet = page.getByRole("application", { name: "Score" });
    await sheet.evaluate((element) => {
      const bounds = element.querySelector(".caret")?.getBoundingClientRect();
      if (!bounds) throw new Error("Missing caret.");
      const cover = document.createElement("div");
      cover.id = "caret-cover";
      Object.assign(cover.style, {
        position: "fixed",
        inset: `${bounds.top}px auto auto ${bounds.left}px`,
        width: `${bounds.width}px`,
        height: `${bounds.height}px`,
        pointerEvents: "auto",
        zIndex: "9999",
      });
      document.body.append(cover);
      if (document.elementFromPoint(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2) !== cover)
        throw new Error("The control does not cover the caret.");
      element.dispatchEvent(new Event("scroll"));
    });
    await expect.poll(() => key.isDisabled()).toBe(true);
    expect(await clef.isDisabled()).toBe(true);
    expect(await dialog(window).count()).toBe(0);
    await sheet.evaluate((element) => {
      document.getElementById("caret-cover")?.remove();
      element.dispatchEvent(new Event("scroll"));
    });

    await expect.poll(() => key.isEnabled()).toBe(true);
    await key.press("Enter");
    expect(await field(window, "Written key").inputValue()).toBe("1");
    await action(window, "Cancel").click();
    expect(await key.evaluate((element) => element === document.activeElement)).toBe(true);
    expect(await window.text()).toBe(caret);
    expect(await meter.isDisabled()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("reopens the chooser on a visible note after a return within the loaded page", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await window.goTo(16);
    const { page: original } = await window.change("3");
    await choose(window, "Key signature", "7");
    await apply(window);

    await window.goTo(17);
    await choose(window, "Key signature", "1");
    const explicit = await apply(window);
    expect(bar(explicit.page, 17)).toMatchObject({ writtenKey: 1, explicitKey: true, inheritedKey: 7 });

    // Bar 16 is now already on the drawn page, beside bar 17 on the same system.
    await window.goTo(16);
    expect(await window.text()).toMatch(/^Bar 16, beat 1,.*fret 3/u);
    expect(await window.isInSight("caret")).toBe(true);
    expect(await window.boxes("selection")).toHaveLength(2);
    const key = button(window, "Key signature");
    await expect.poll(() => key.isEnabled()).toBe(true);
    await key.press("Enter");
    expect(await field(window, "Written key").inputValue()).toBe("7");
    await field(window, "Written key").selectOption("inherit");
    const inherited = await apply(window);
    expect(bar(inherited.page, 16)).toMatchObject({ writtenKey: 1 });
    expect(bar(inherited.page, 16).explicitKey).toBeUndefined();
    expect(bar(inherited.page, 17)).toMatchObject({ writtenKey: 1, explicitKey: true, inheritedKey: 1 });
    expect(tones(inherited.page, 16)).toEqual(tones(original, 16));
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
