import { randomUUID } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
const exercise = fileURLToPath(new URL("../../../tests/fixtures/import/let-ring/ring.gp", import.meta.url));

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-let-ring-"));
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
const ring = (window: Window) => button(window, "Let ring");
const effect = (window: Window) => window.page.locator(".drawing svg text").filter({ hasText: /^LetRing$/ });
const inspector = (window: Window) => window.page.getByRole("complementary", { name: "Inspector" });

async function call<T>(window: Window, name: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === name && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  return result.ok;
}

function tones(page: Page, bar = 1, track = 0) {
  const measure = page.score.measures.find(({ number }) => number === bar)?.measure;
  return page.score.parts[track]?.staves[0]?.bars
    .find((bar) => bar.measure === measure)
    ?.voices.flatMap(({ cells }) => cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])));
}

async function checkToggle(window: Window, pressed: boolean) {
  await expect.poll(() => ring(window).isEnabled()).toBe(true);
  expect(await ring(window).getAttribute("aria-pressed")).toBe(String(pressed));
}

async function clickFret(window: Window, fret: string) {
  await window.click((await window.frets()).find(({ text }) => text === fret));
}

async function changeRing(window: Window, key = false) {
  const edit = await call<Submitted>(window, "submit", () =>
    key ? ring(window).press("Space") : ring(window).click(),
  );
  expect(edit.reply.result).toBe("done");
  await window.settle();
  return edit.page;
}

async function releaseFrame(window: Window, key: number) {
  const preview = await call<Preview>(window, "preview", () => button(window, "Play MIDI preview").click());
  await button(window, "Stop MIDI preview").click();
  expect(preview.rate).toBe(48_000);
  return preview.holds.find(({ start, key: midi }) => start === 0 && midi === key)?.end;
}

test("a marked tone rings across another string, follows its linked fret, and reopens after duplication", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page, shortcuts } = window;
  expect(await ring(window).isDisabled()).toBe(true);
  await window.press("3", "ArrowDown", "2", "Enter", "ArrowRight", "4", "ArrowRight", "ArrowUp", "5");
  await clickFret(window, "3");
  await checkToggle(window, false);

  await page.evaluate(() => {
    class OfflinePreview extends OfflineAudioContext {
      constructor() {
        super(1, 48_000, 48_000);
      }
      private phase: AudioContextState = "suspended";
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

  expect(await releaseFrame(window, 67)).toBe(24_000);
  const marked = await changeRing(window, true);
  expect(await window.hasFocus()).toBe(true);
  const markedNote = tones(marked)?.find(({ letRing }) => letRing);
  expect(markedNote?.stop).toEqual({ string: 1, fret: 3 });
  expect(tones(marked)?.map(({ letRing }) => letRing)).toEqual([true, undefined, undefined, undefined]);
  expect(await releaseFrame(window, 67)).toBe(48_000);
  await checkToggle(window, true);
  expect(await effect(window).count()).toBe(1);
  expect(await inspector(window).getByText("Let ring", { exact: true }).count()).toBe(1);
  expect(await window.boxes("selection")).toHaveLength(2);

  await clickFret(window, "2");
  await checkToggle(window, false);
  expect(await effect(window).count()).toBe(1);
  expect(await inspector(window).getByText("Let ring", { exact: true }).count()).toBe(0);
  const firstFret = (await window.frets()).find(({ text }) => text === "3");
  if (!firstFret) throw new Error("Missing first-string fret.");
  const heads = (await window.heads())
    .filter(({ x, y }) => Math.abs(x - firstFret.x) < 3 && y < firstFret.y)
    .sort((upper, lower) => upper.y - lower.y);
  expect(heads).toHaveLength(2);
  await window.click(heads[0]);
  await checkToggle(window, true);
  expect(await window.text()).toContain("string 1 fret 3");
  expect(await window.boxes("selection")).toHaveLength(2);

  const undone = await window.change(shortcuts.undo);
  expect(tones(undone.page)?.some(({ letRing }) => letRing)).toBe(false);
  expect(await effect(window).count()).toBe(0);
  const redone = await window.change(shortcuts.redo);
  expect(tones(redone.page)?.find(({ letRing }) => letRing)?.note).toBe(markedNote?.note);
  expect(await effect(window).count()).toBe(1);
  const refretted = await window.change("7");
  expect(tones(refretted.page)?.find(({ letRing }) => letRing)).toMatchObject({
    note: markedNote?.note,
    stop: { string: 1, fret: 7 },
  });
  expect(await effect(window).count()).toBe(1);

  await window.press("1");
  expect(await ring(window).isDisabled()).toBe(true);
  await window.press("Escape");
  await checkToggle(window, true);
  await button(window, "Select bar 1").click();
  await window.settle();
  expect(await ring(window).isDisabled()).toBe(true);
  const duplicated = await window.change(shortcuts.duplicateBars);
  const copied = tones(duplicated.page, 2);
  expect(copied?.map(({ stop, letRing }) => [stop?.string, stop?.fret, letRing])).toEqual([
    [1, 7, true],
    [2, 2, undefined],
    [2, 4, undefined],
    [1, 5, undefined],
  ]);
  expect(copied?.[0]?.note).not.toBe(markedNote?.note);
  expect(await effect(window).count()).toBe(2);

  await button(window, "Save project").click();
  await button(window, /^Project library, Project 1 · Saved$/).click();
  const closed = await call(window, "project", () => button(window, "Close project…").click(), "closeProject");
  expect(closed).toEqual({ kind: "closed", session: duplicated.page.score.session });
  const fresh = await desk.open({ width: 1280, height: 800 });
  await button(fresh, /^Project library, Unsaved score/).click();
  const opened = await call<ProjectResult>(fresh, "project", () => button(fresh, "Open Project 1").click(), "open");
  if (opened.kind !== "opened") throw new Error("Missing reopened project.");
  await fresh.settle();
  expect(opened.page.score.session).not.toBe(duplicated.page.score.session);
  expect(opened.page.canUndo).toBe(false);
  expect([1, 2].map((bar) => tones(opened.page, bar)?.map(({ letRing }) => letRing))).toEqual([
    [true, undefined, undefined, undefined],
    [true, undefined, undefined, undefined],
  ]);
  expect(await effect(fresh).count()).toBe(2);
  expect(window.complaints).toEqual([]);
  expect(fresh.complaints).toEqual([]);
});

test("an original imported GP8 chord shows one technique and the exact marked tone can be edited", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const [chooser] = await Promise.all([
    window.page.waitForEvent("filechooser"),
    button(window, "Import score…").click(),
  ]);
  await chooser.setFiles(exercise);
  await button(window, "Open imported score").click();
  await window.settle();
  expect(await effect(window).count()).toBe(1);
  const frets = await window.frets();
  expect(frets.length).toBeGreaterThanOrEqual(4);
  const firstBeat = frets.filter(({ x }) => Math.abs(x - (frets[0]?.x ?? -100)) < 3).sort((a, b) => a.y - b.y);
  expect(firstBeat).toHaveLength(2);
  await window.click(firstBeat[1]);
  await checkToggle(window, false);
  await window.click(firstBeat[0]);
  await checkToggle(window, true);
  const changed = await changeRing(window);
  expect(tones(changed)?.map(({ letRing }) => letRing)).toEqual([undefined, undefined, undefined, undefined]);
  expect(await effect(window).count()).toBe(0);
  expect(window.complaints).toEqual([]);
});

test("a technique on the second guitar stays there through track switches and has no target on a pitched score", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  await window.choose("guitarDuo");
  const track = (number: number) => inspector(window).getByRole("button", { name: `Select track ${number}` });
  await track(2).click();
  await window.settle();
  await checkToggle(window, false);
  const second = await changeRing(window);
  expect(tones(second, 1, 0)?.map(({ letRing }) => letRing)).toEqual([undefined]);
  expect(tones(second, 1, 1)?.map(({ letRing }) => letRing)).toEqual([true, undefined]);
  await track(1).click();
  await window.settle();
  await checkToggle(window, false);
  expect(await effect(window).count()).toBe(0);
  await track(2).click();
  await window.settle();
  await checkToggle(window, true);
  expect(await effect(window).count()).toBe(1);
  await window.choose("piano");
  expect(await ring(window).isDisabled()).toBe(true);
  expect(await effect(window).count()).toBe(0);
  expect(window.complaints).toEqual([]);
});

async function openSlow() {
  const window = await desk.open({ width: 1280, height: 800, path: "test/chrome/slow.html" });
  const finish = async (index: number) => {
    await window.page.waitForFunction((index) => globalThis.window.layouts.length > index, index);
    await window.page.evaluate((index) => {
      const completed = globalThis.window.layouts[index];
      if (!completed) throw new Error(`Missing drawing ${index}`);
      completed();
    }, index);
    await window.settle();
  };
  await finish(0);
  return { window, finish };
}

test.each([
  ["Let ring", { letRing: true }, /^LetRing$/],
  ["Palm mute", { palmMute: true }, /^P\.M\.$/],
  ["Dead note", { articulation: "dead" }, /^\uE0AA$/],
] as const)("old note ink and a superseded zoom cannot authorize %s", async (kind, technique, label) => {
  const { window, finish } = await openSlow();
  const control = button(window, kind);
  const check = async (pressed: boolean) => {
    await expect.poll(() => control.isEnabled()).toBe(true);
    expect(await control.getAttribute("aria-pressed")).toBe(String(pressed));
  };
  await window.change("3");
  expect(await control.isDisabled()).toBe(true);
  await finish(1);
  await check(false);

  const changed = await window.change("5");
  expect((await window.frets()).map(({ text }) => text)).toEqual(["3"]);
  expect(await control.isDisabled()).toBe(true);
  await window.press(window.shortcuts.zoomIn);
  expect(await control.isDisabled()).toBe(true);
  await finish(2);
  expect(await control.isDisabled()).toBe(true);
  await finish(3);
  await check(false);
  expect((await window.frets()).map(({ text }) => text)).toEqual(["5"]);

  const marked = await call<Submitted>(window, "submit", () => control.click());
  expect(marked.reply.result).toBe("done");
  await window.settle();
  expect(tones(marked.page)?.[0]).toMatchObject({ note: tones(changed.page)?.[0]?.note, ...technique });
  expect(await control.isDisabled()).toBe(true);
  await finish(4);
  await check(true);
  expect(await window.page.locator(".drawing svg text").filter({ hasText: label }).count()).toBe(1);
  expect(window.complaints).toEqual([]);
});

function gate() {
  let open!: () => void;
  const wait = new Promise<void>((ready) => {
    open = ready;
  });
  return { wait, open };
}

test("a stale mark retires dependent digits queued before the reply and typed over the old ink", async () => {
  const { window, finish } = await openSlow();
  const { page } = window;
  await window.change("7");
  await finish(1);
  await checkToggle(window, false);

  const arrived = gate();
  const release = gate();
  const actions: string[] = [];
  await page.route("**/session", async (route) => {
    const data = route.request().postDataJSON() as { call: string; intent: Intent };
    if (data.call !== "submit") {
      await route.continue();
      return;
    }
    const { intent } = data;
    const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
    actions.push(edit?.do ?? intent.action.do);
    if (edit?.do !== "setLetRing") {
      await route.continue();
      return;
    }
    const deletion = await route.fetch({
      postData: {
        ...data,
        intent: {
          ...intent,
          operation: randomUUID().replaceAll("-", ""),
          action: { do: "edit", edits: [{ do: "deleteNote", note: edit.note }] },
        },
      },
    });
    const removed = (await deletion.json()) as { ok?: Submitted };
    expect(removed.ok?.reply.result).toBe("done");

    const reply = await route.fetch();
    const stale = (await reply.json()) as { ok?: Submitted };
    expect(stale.ok?.reply.result).toBe("stale");
    arrived.open();
    await release.wait;
    await route.fulfill({ response: reply });
  });

  await ring(window).click();
  try {
    await arrived.wait;
    expect(await window.hasFocus()).toBe(true);
    await page.keyboard.press("5");
  } finally {
    release.open();
  }
  await window.settle();

  expect((await window.frets()).map(({ text }) => text)).toEqual(["7"]);
  expect(await window.text()).toContain("empty");
  expect(actions).toEqual(["setLetRing"]);
  await window.press("6");
  expect(actions).toEqual(["setLetRing"]);

  await finish(2);
  expect(await window.frets()).toEqual([]);
  const deliberate = await window.change("4");
  expect(tones(deliberate.page)?.[0]).toMatchObject({ stop: { string: 1, fret: 4 } });
  expect(actions).toEqual(["setLetRing", "insertFret"]);
  await finish(3);
  await checkToggle(window, false);
  expect(window.complaints).toEqual([]);
});

test("Let ring is natively disabled during acknowledgement and a project prompt, then becomes available", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  await window.change("7");
  await checkToggle(window, false);
  const control = page.locator('button[aria-label="Let ring"]');
  const disabled = () => control.evaluate((element) => (element as HTMLButtonElement).disabled);
  const arrived = gate();
  const release = gate();
  let submissions = 0;
  await page.route("**/session", async (route) => {
    const data = route.request().postDataJSON() as { call: string; intent?: Intent };
    const action = data.intent?.action;
    if (data.call !== "submit" || action?.do !== "edit" || action.edits[0]?.do !== "setLetRing") {
      await route.continue();
      return;
    }
    submissions += 1;
    const reply = await route.fetch();
    arrived.open();
    await release.wait;
    await route.fulfill({ response: reply });
  });

  await ring(window).press("Space");
  try {
    await arrived.wait;
    await expect.poll(disabled).toBe(true);
    expect(await control.getAttribute("aria-pressed")).toBe("false");
    expect(await window.hasFocus()).toBe(true);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["7"]);
    await control.evaluate((element) => (element as HTMLButtonElement).click());
    expect(submissions).toBe(1);
  } finally {
    release.open();
  }
  await window.settle();
  await checkToggle(window, true);

  const result = await call<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
  if (result.kind !== "saved") throw new Error("Missing saved project.");
  await window.settle();
  await window.change("4");
  await checkToggle(window, true);
  await button(window, `Project library, Project ${result.project.id} · Edited`).click();
  await button(window, "Close project…").click();
  const dialog = page.getByRole("dialog", { name: `Close Project ${result.project.id}?`, exact: true });
  await dialog.waitFor();
  expect(await disabled()).toBe(true);
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await dialog.waitFor({ state: "hidden" });
  await checkToggle(window, true);

  const cleared = await changeRing(window);
  expect(tones(cleared)?.[0]?.letRing).toBeUndefined();
  expect(submissions).toBe(2);
  expect(window.complaints).toEqual([]);
});
