import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window as TestWindow } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-repeat-"));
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

const button = (window: TestWindow, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const dialog = (window: TestWindow) => window.page.getByRole("dialog", { name: "Repeat section", exact: true });
const repeatType = (window: TestWindow) => dialog(window).getByRole("combobox", { name: "Repeat type", exact: true });
const field = (window: TestWindow, name: string) => dialog(window).getByRole("spinbutton", { name, exact: true });
const action = (window: TestWindow, name: string) => dialog(window).getByRole("button", { name, exact: true });
const focused = (element: Element) => element === document.activeElement;
const tones = (page: Page) =>
  page.score.parts.flatMap(({ staves }) =>
    staves.flatMap(({ bars }) =>
      bars.flatMap(({ voices }) =>
        voices.flatMap(({ cells }) => cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : []))),
      ),
    ),
  );

async function answer<T>(window: TestWindow, call: string, run: () => Promise<unknown>, action?: string) {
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

async function apply(window: TestWindow, run = () => action(window, "Apply").click()) {
  const { body, request } = await answer<Submitted>(window, "submit", run);
  expect(body.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
  await expect.poll(() => dialog(window).count()).toBe(0);
  expect(await window.hasFocus()).toBe(true);
  return { page: body.page, request };
}

async function fourAttacks(window: TestWindow) {
  await window.goTo(5);
  await window.press(window.shortcuts.extendToEnd, window.shortcuts.deleteBars);
  const deletion = window.page.getByRole("dialog", { name: "Delete selected bars?" });
  const { body } = await answer<Submitted>(window, "submit", () =>
    deletion.getByRole("button", { name: "Delete bars" }).click(),
  );
  expect(body.reply.result).toBe("done");
  expect(body.page.score.measureCount).toBe(4);
  await window.goTo(1);
  const frets = [3, 5, 7, 9];
  let source: Page | undefined;
  for (const [index, fret] of frets.entries()) {
    if (index) await window.goTo(index + 1);
    source = (await window.change(String(fret))).page;
  }
  if (!source) throw new Error("Missing the written score.");
  return source;
}

test("opens one keyboard chooser, cancels cleanly, and applies the complete two-ending section", async () => {
  const window = await desk.open({ width: 980, height: 720 });
  try {
    const source = await fourAttacks(window);
    await window.goTo(2);
    await window.click((await window.frets()).find(({ text }) => text === "5"));
    const selection = await window.text();
    const opener = button(window, "Alternate ending");
    await expect.poll(() => opener.isEnabled()).toBe(true);
    await opener.press("Enter");
    expect(await repeatType(window).evaluate(focused)).toBe(true);
    expect(await field(window, "Start bar").inputValue()).toBe("1");
    expect(await field(window, "First ending starts at bar").inputValue()).toBe("2");
    expect(await field(window, "Second ending starts at bar").inputValue()).toBe("3");
    expect(await field(window, "Last bar").inputValue()).toBe("3");
    expect(await dialog(window).evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
    await window.press("Escape");
    expect(await opener.evaluate(focused)).toBe(true);
    expect(await window.text()).toBe(selection);

    await opener.press("Enter");
    const { page: repeated, request } = await apply(window, async () => {
      for (const name of ["Start bar", "First ending starts at bar", "Second ending starts at bar", "Last bar"]) {
        await window.press("Tab");
        expect(await field(window, name).evaluate(focused), name).toBe(true);
      }
      await window.press("Tab");
      expect(await action(window, "Cancel").evaluate(focused)).toBe(true);
      await window.press("Tab");
      expect(await action(window, "Apply").evaluate(focused)).toBe(true);
      await window.page.keyboard.down("Enter");
      await window.page.keyboard.down("Enter");
      await window.page.keyboard.up("Enter");
    });
    const section = { kind: "alternate", start: 1, first: 2, second: 3, last: 3 };
    expect(request.intent.action).toEqual({
      do: "edit",
      edits: [
        {
          do: "setRepeatSection",
          staff: source.staff,
          at: { measure: source.score.measures[1]?.measure, number: 2 },
          section,
        },
      ],
    });
    expect(repeated.score).toMatchObject({ repeatSections: [section], repeatEditing: true, nonlinearForm: "repeat" });
    expect(tones(repeated)).toEqual(tones(source));
    expect(await window.text()).toBe(selection);
    expect(await window.boxes("selection")).toHaveLength(2);

    await button(window, "Repeat end").click();
    expect(await field(window, "Start bar").inputValue()).toBe("1");
    expect(await action(window, "Apply").isDisabled()).toBe(true);
    await repeatType(window).selectOption({ label: "Clear repeat" });
    const { page: cleared } = await apply(window);
    expect(cleared.score).not.toHaveProperty("repeatSections");
    expect(cleared.score).not.toHaveProperty("nonlinearForm");
    expect(tones(cleared)).toEqual(tones(source));
    expect(await button(window, "Time signature").isEnabled()).toBe(true);
    const { page: undone } = await window.change(window.shortcuts.undo);
    expect(undone.score).toMatchObject({ repeatSections: [section] });
    const { page: ordinary } = await window.change(window.shortcuts.undo);
    expect(ordinary.score).not.toHaveProperty("repeatSections");
    expect(tones(ordinary)).toEqual(tones(source));
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

async function installClock(window: TestWindow) {
  await window.page.evaluate(() => {
    let frames = 0;
    let reads = 0;
    const noop = () => {};
    class SilentOutput {
      readonly sampleRate = 48_000;
      readonly destination = {};
      state = "suspended";
      get currentTime() {
        reads += 1;
        return frames / this.sampleRate;
      }
      async resume() {
        this.state = "running";
      }
      async close() {
        this.state = "closed";
      }
      createChannelMerger() {
        return { connect: noop, disconnect: noop };
      }
      createGain() {
        return {
          connect: noop,
          disconnect: noop,
          gain: {
            value: 0,
            cancelScheduledValues: noop,
            setValueAtTime: noop,
            linearRampToValueAtTime: noop,
            exponentialRampToValueAtTime: noop,
          },
        };
      }
      createOscillator() {
        return { frequency: { value: 0 }, connect: noop, disconnect: noop, start: noop, stop: noop };
      }
    }
    Object.defineProperty(globalThis, "AudioContext", { value: SilentOutput });
    Object.defineProperty(globalThis, "repeatClock", {
      value: {
        set: (next: number) => {
          frames = next;
          return reads;
        },
        reads: () => reads,
      },
    });
  });
}

declare global {
  interface Window {
    repeatClock: { set: (frame: number) => number; reads: () => number };
  }
}

async function advance(window: TestWindow, from: number, through: number) {
  for (let frame = from + 3600; ; frame += 3600) {
    const next = Math.min(frame, through);
    const prior = await window.page.evaluate((next) => globalThis.window.repeatClock.set(next), next);
    await window.page.waitForFunction((prior) => globalThis.window.repeatClock.reads() > prior, prior);
    if (next === through) return;
  }
}

async function audioPitches(window: TestWindow, preview: Preview, starts: readonly number[]) {
  const lead = 1440;
  await window.page.addScriptTag({ url: "/test/chrome/offline-transport.ts", type: "module" });
  return window.page.evaluate(
    async ({ preview, starts, lead }) => {
      const end = (starts.at(-1) ?? 0) + 24_000;
      const context = new OfflineAudioContext(1, lead + end, 48_000);
      const transport = globalThis.window.offlineTransportFor(context, preview, 1, false);
      try {
        transport.update();
        const updates = [];
        for (let frame = 3600; frame < end; frame += 3600) {
          updates.push(
            context.suspend(frame / 48_000).then(() => {
              transport.update();
              return context.resume();
            }),
          );
        }
        const [audio] = await Promise.all([context.startRendering(), ...updates]);
        const samples = audio.getChannelData(0);
        return starts.map((start) => {
          const crossings: number[] = [];
          for (let i = lead + start + 4800; i < lead + start + 9600; i += 1) {
            const left = Number(samples[i - 1]);
            const right = Number(samples[i]);
            if (left <= 0 && right > 0) crossings.push(i - 1 - left / (right - left));
          }
          const first = crossings[0];
          const last = crossings.at(-1);
          if (first === undefined || last === undefined || crossings.length < 20)
            throw new Error(`Silent attack at ${start}.`);
          return ((crossings.length - 1) * 48_000) / (last - first);
        });
      } finally {
        transport.dispose();
      }
    },
    { preview, starts, lead },
  );
}

function repeatDots(window: TestWindow) {
  return window.page.locator(".drawing svg text").filter({ hasText: /^\uE044$/u });
}

test("preserves the linked tone and follows the performed return and alternate ending", async () => {
  let window = await desk.open({ width: 1440, height: 900 });
  try {
    const source = await fourAttacks(window);
    await window.goTo(2);
    await button(window, "Alternate ending").click();
    const { page: repeated } = await apply(window);
    await expect.poll(() => repeatDots(window).count()).toBe(8);
    expect(
      (await window.page.locator(".drawing svg g.tl-ending-1 text").allTextContents()).map((text) => text.trim()),
    ).toEqual(["1."]);
    expect(
      (await window.page.locator(".drawing svg g.tl-ending-2 text").allTextContents()).map((text) => text.trim()),
    ).toEqual(["2."]);

    await window.goTo(1);
    const before = await window.headOf("3");
    if (!before) throw new Error("Missing written body attack.");
    await window.click(before);
    expect(await window.text()).toContain("fret 3");
    expect(await window.boxes("selection")).toHaveLength(2);
    await window.click((await window.frets()).find(({ text }) => text === "3"));
    const { page: changed } = await window.change("4");
    expect(tones(changed).map(({ midi }) => midi)).toEqual([68, 69, 71, 73]);
    expect(tones(changed).map(({ note }) => note)).toEqual(tones(source).map(({ note }) => note));
    expect(changed.score).toMatchObject({
      repeatSections: [{ kind: "alternate", start: 1, first: 2, second: 3, last: 3 }],
    });
    const after = await window.headOf("4");
    if (!after) throw new Error("Missing the edited body on staff and TAB.");
    const edit = await window.text();
    expect(edit).toMatch(/^Bar 1, beat 1,.*fret 4/u);

    await installClock(window);
    const { body: preview } = await answer<Preview>(window, "preview", () =>
      button(window, "Play MIDI preview").click(),
    );
    const visits = [1, 2, 1, 3, 4];
    const starts = [0, 96000, 192000, 288000, 384000];
    expect(preview.bars.slice(0, 5).map(({ number, start }) => [number, start])).toEqual(
      visits.map((bar, i) => [bar, starts[i]]),
    );
    expect(preview.endFrame).toBe(480000);
    expect(preview.holds.map(({ key, start }) => [key, start])).toEqual([
      [68, 0],
      [69, 96000],
      [68, 192000],
      [71, 288000],
      [73, 384000],
    ]);
    const follow = button(window, "Follow playback");
    if ((await follow.getAttribute("aria-pressed")) !== "true") await follow.click();
    const playhead = window.page.locator(".score-playhead:visible");
    const locations: number[] = [];
    let frame = 0;
    for (const [i, start] of starts.entries()) {
      await advance(window, frame, start + 1441);
      frame = start + 1441;
      await expect.poll(() => window.page.locator(".playback-bar").innerText()).toBe(`Bar ${visits[i]}`);
      await playhead.waitFor({ state: "visible" });
      const box = await playhead.boundingBox();
      if (!box) throw new Error(`Missing playhead for visit ${i}.`);
      locations.push(box.x);
      for (const label of ["Repeat start", "Repeat end", "Alternate ending"])
        expect(await button(window, label).isDisabled()).toBe(true);
    }
    expect(locations[0]).toBeCloseTo(locations[2] ?? Number.NaN, 0);
    expect(locations[1]).toBeGreaterThan(locations[0] ?? Number.NaN);
    expect(locations[3]).toBeGreaterThan(locations[1] ?? Number.NaN);
    await button(window, "Stop MIDI preview").click();
    await window.settle();
    expect(await window.text()).toBe(edit);
    expect(await window.boxes("selection")).toHaveLength(2);
    const heard = await audioPitches(window, preview, starts);
    for (const [index, hz] of [415.3, 440.0, 415.3, 493.9, 554.4].entries())
      expect(Math.abs((heard[index] ?? 0) - hz)).toBeLessThan(2);

    const { body: saved } = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, "Save project").click(),
      "save",
    );
    if (saved.kind !== "saved") throw new Error("The repeated score did not save.");
    await button(window, /^Project library,/u).click();
    await answer(window, "project", () => button(window, "Close project…").click(), "closeProject");
    await window.page.close();
    window = await desk.open();
    await button(window, "Project library, Unsaved score").click();
    const { body: reopened } = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, `Open Project ${saved.project.id}`).click(),
      "open",
    );
    if (reopened.kind !== "opened") throw new Error("The repeated score did not reopen.");
    expect(reopened.page.score.session).not.toBe(repeated.score.session);
    expect(reopened.page.score).toMatchObject({
      repeatSections: [{ kind: "alternate", start: 1, first: 2, second: 3, last: 3 }],
    });
    await expect.poll(() => repeatDots(window).count()).toBe(8);
    expect(tones(reopened.page).map(({ midi }) => midi)).toEqual([68, 69, 71, 73]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("keeps ordinary controls honest in another window and draws a complete clipped group", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const { body: secondVoice } = await answer<Submitted>(window, "submit", () => button(window, "Voice 2").click());
    expect(secondVoice.reply.result).toBe("done");
    await button(window, "Repeat start").click();
    expect(await field(window, "Start bar").inputValue()).toBe("1");
    expect(await field(window, "End bar").inputValue()).toBe("1");
    await field(window, "Total plays").fill("3");
    const { page: counted } = await apply(window);
    expect(counted.score).toMatchObject({ repeatSections: [{ kind: "counted", start: 1, end: 1, times: 3 }] });
    expect(await page.locator(".drawing svg text").filter({ hasText: /^x3$/u }).count()).toBeGreaterThan(0);
    await expect.poll(() => repeatDots(window).count()).toBe(8);

    const { body: far } = await answer<Page>(window, "read", () => window.goTo(17));
    expect(far.score.measures.at(0)?.number).toBeGreaterThan(1);
    expect(far.score).not.toHaveProperty("repeatSections");
    expect(far.score).toMatchObject({ nonlinearForm: "repeat", repeatEditing: true });
    expect(await repeatDots(window).count()).toBe(0);
    expect(await button(window, "Bar").isDisabled()).toBe(true);
    expect(await button(window, "Time signature").isDisabled()).toBe(true);
    expect(await button(window, "Voice 3").isDisabled()).toBe(true);
    expect(await button(window, "Voice 1").isEnabled()).toBe(true);
    const { body: firstVoice } = await answer<Page>(window, "read", () => button(window, "Voice 1").click());
    expect(firstVoice.voice).toBe(1);
    expect(await button(window, "Next bar").isEnabled()).toBe(true);
    await button(window, "Select bar 17 on all tracks").click();
    for (const label of ["Repeat start", "Repeat end", "Alternate ending"])
      expect(await button(window, label).isDisabled()).toBe(true);
    await window.press("Escape");
    expect(await window.text()).toMatch(/^Bar 17,/u);

    await button(window, "Alternate ending").click();
    await field(window, "Start bar").fill("2");
    await field(window, "First ending starts at bar").fill("4");
    await field(window, "Second ending starts at bar").fill("18");
    await field(window, "Last bar").fill("19");
    const { page: clipped } = await apply(window);
    const alternate = { kind: "alternate", start: 2, first: 4, second: 18, last: 19 };
    expect(clipped.score).toMatchObject({ repeatSections: [alternate] });
    const firstEnding = page.locator(".drawing svg g.tl-ending-1");
    const secondEnding = page.locator(".drawing svg g.tl-ending-2");
    const clippedLabels = (await firstEnding.locator("text").allTextContents()).map((text) => text.trim());
    expect(clippedLabels).toContain("1. (cont.)");
    expect(clippedLabels).not.toContain("1.");
    expect((await secondEnding.locator("text").allTextContents()).map((text) => text.trim())).toContain("2.");
    const continuation = firstEnding.filter({ hasText: "1. (cont.)" }).first();
    const bracket = await continuation.locator("path").first().boundingBox();
    const label = await continuation.locator("text").boundingBox();
    if (!bracket || !label) throw new Error("Missing clipped bracket geometry.");
    expect(bracket.width).toBeGreaterThan(label.width);
    expect(await page.locator(".drawing svg").count()).toBeGreaterThan(1);

    const { body: firstPage } = await answer<Page>(window, "read", () => window.goTo(1));
    expect(firstPage.score.measures.at(-1)?.number).toBe(16);
    expect(firstPage.score).toMatchObject({
      repeatSections: [{ kind: "counted", start: 1, end: 1, times: 3 }, alternate],
    });
    expect((await firstEnding.locator("text").allTextContents()).map((text) => text.trim())).toContain("1.");
    expect(await secondEnding.count()).toBe(0);
    await window.goTo(2);
    await button(window, "Repeat start").click();
    await field(window, "Start bar").fill("1");
    const { body: overlap } = await answer<Submitted>(window, "submit", () => action(window, "Apply").click());
    expect(overlap.reply).toMatchObject({ result: "refused", refusal: { reason: "repeatOverlap" } });
    expect(overlap.page.score.revision).toBe(firstPage.score.revision);
    expect(await field(window, "Start bar").inputValue()).toBe("1");
    expect(await dialog(window).getByRole("alert").innerText()).toMatch(/overlap|another repeat/u);
    await action(window, "Cancel").click();
    expect(await window.text()).toMatch(/^Bar 2,/u);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("keeps a scrolled-away draft and checks the original operation after a malformed acknowledgement", async () => {
  const window = await desk.open({ width: 1280, height: 760, scale: 2 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const tabs = page.getByRole("tablist", { name: "Open scores" }).getByRole("tab");
    const source = await tabs.and(page.locator('[aria-selected="true"]')).getAttribute("data-document");
    if (!source) throw new Error("Missing the originating score tab.");
    const { body: other } = await answer<Page>(window, "open", () => button(window, "New score").click());
    const otherTab = tabs.and(page.locator(`[data-document="${other.score.session}"]`));
    const sourceTab = tabs.and(page.locator(`[data-document="${source}"]`));
    await sourceTab.click();
    await window.goTo(16);
    const selection = await window.text();
    const opener = button(window, "Repeat end");
    await opener.press("Enter");
    await field(window, "Total plays").fill("4");
    const writes: unknown[] = [];
    let hide = true;
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request?.intent?.action?.edits?.[0]?.do === "setRepeatSection") {
        writes.push(request);
        const response = await route.fetch();
        if (hide) await route.fulfill({ response, json: { ok: null } });
        else await route.fulfill({ response });
      } else if (hide && writes.length > 0 && request.call === "read") {
        const response = await route.fetch();
        await route.fulfill({ response, json: { ok: null } });
      } else {
        await route.continue();
      }
    });
    const sheet = page.getByRole("application", { name: "Score" });
    const top = await sheet.evaluate((element) => {
      const top = element.scrollTop;
      element.scrollTop = 0;
      element.dispatchEvent(new Event("scroll"));
      return top;
    });
    expect(top).toBeGreaterThan(0);
    await expect.poll(() => action(window, "Apply").isDisabled()).toBe(true);
    expect(await field(window, "Total plays").isDisabled()).toBe(true);
    await action(window, "Apply").evaluate((element: HTMLButtonElement) => element.click());
    expect(writes).toEqual([]);
    await sheet.evaluate((element, top) => {
      element.scrollTop = top;
      element.dispatchEvent(new Event("scroll"));
    }, top);
    await expect.poll(() => action(window, "Apply").isEnabled()).toBe(true);
    expect(await field(window, "Total plays").inputValue()).toBe("4");
    await otherTab.evaluate((element: HTMLButtonElement) => element.click());
    expect(await sourceTab.getAttribute("aria-selected")).toBe("true");

    await action(window, "Apply").click();
    const check = action(window, "Check edit result");
    await expect.poll(() => check.isEnabled(), { timeout: 15_000 }).toBe(true);
    expect(writes.length).toBeGreaterThan(0);
    expect(await action(window, "Cancel").isDisabled()).toBe(true);
    await window.press("Escape");
    await otherTab.evaluate((element: HTMLButtonElement) => element.click());
    expect(await sourceTab.getAttribute("aria-selected")).toBe("true");
    expect(await dialog(window).isVisible()).toBe(true);
    hide = false;
    const { page: confirmed } = await apply(window, () => check.click());
    expect(writes.length).toBeGreaterThan(1);
    expect(writes.every((request) => JSON.stringify(request) === JSON.stringify(writes[0]))).toBe(true);
    expect(confirmed.score).toMatchObject({ repeatSections: [{ kind: "counted", start: 16, end: 16, times: 4 }] });
    expect(await window.text()).toBe(selection);
    await page.unrouteAll({ behavior: "wait" });
    const { page: undo } = await window.change(window.shortcuts.undo);
    expect(undo.score).not.toHaveProperty("repeatSections");
    await otherTab.click();
    expect(await otherTab.getAttribute("aria-selected")).toBe("true");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.unrouteAll({ behavior: "wait" });
    await page.close();
  }
});

test("explains repeat eligibility on a percussion score", async () => {
  const window = await desk.open();
  try {
    await window.choose("percussion");
    const labels = ["Repeat start", "Repeat end", "Alternate ending"];
    for (const label of labels) {
      const tool = button(window, label);
      expect(await tool.isDisabled(), label).toBe(true);
      expect(await tool.getAttribute("aria-description"), label).toBe(
        "Repeat editing needs full measured bars at a steady tempo in a supported pitched or guitar score without audio tracks, percussion or grace notes",
      );
    }
    expect(await dialog(window).count()).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
