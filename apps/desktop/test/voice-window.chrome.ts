import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-voice-window-"));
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
const voice = (window: Window, n: number) => button(window, `Voice ${n}`);
const sheet = (window: Window) => window.page.getByRole("application", { name: "Score", exact: true });

function collect(window: Window) {
  const calls: { call: string; intent?: Intent }[] = [];
  window.page.on("request", (request) => {
    if (request.url().endsWith("/session")) calls.push(request.postDataJSON());
  });
  return calls;
}

async function currentVoice(window: Window, n: number) {
  await expect.poll(() => voice(window, n).getAttribute("aria-current")).toBe("true");
}

async function trackTwo(window: Window) {
  const track = window.page.getByRole("tabpanel", { name: "Track", exact: true });
  await track.getByRole("button", { name: "Select track 2", exact: true }).click();
  await window.settle();
}

async function addVoice(window: Window, n: number) {
  const slot = voice(window, n);
  await expect.poll(() => slot.isEnabled()).toBe(true);
  const [reply] = await Promise.all([
    window.page.waitForResponse(
      (response) => response.url().endsWith("/session") && response.request().postDataJSON().call === "submit",
    ),
    slot.press("Space"),
  ]);
  const { ok } = (await reply.json()) as { ok: Submitted };
  await window.settle();
  await currentVoice(window, n);
  return ok;
}

function tones(page: Page, track: number, voice: number) {
  return page.score.parts[track - 1]?.staves[0]?.bars[0]?.voices
    .find((slot) => slot.voice === voice)
    ?.cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes.map(({ note, stop }) => ({ note, stop })) : []));
}

test("an explicit empty Voice 4 slot on guitar 2 can be edited and switched without another write", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const track = page.getByRole("tabpanel", { name: "Track", exact: true });
    await track.getByRole("button", { name: "Select track 2", exact: true }).click();
    await window.settle();
    const voice = (n: number) => page.getByRole("button", { name: `Voice ${n}`, exact: true });
    await expect
      .poll(
        async () => ({
          voice: await voice(4).isEnabled(),
          slot: await voice(4).textContent(),
          visible: await window.caretInSight(),
        }),
        { message: "the second guitar can create Voice 4 directly" },
      )
      .toEqual({ voice: true, slot: "4+", visible: true });
    expect(await voice(4).textContent()).toContain("+");
    const seen: Intent[] = [];
    page.on("request", (request) => {
      if (!request.url().endsWith("/session")) return;
      const call = request.postDataJSON();
      if (call.call === "submit") seen.push(call.intent);
    });
    const [reply] = await Promise.all([
      page.waitForResponse(
        (response) => response.url().endsWith("/session") && response.request().postDataJSON().call === "submit",
      ),
      voice(4).press("Space"),
    ]);
    const { ok: added } = (await reply.json()) as { ok: Submitted };
    await window.settle();
    expect(added.page.voice).toBe(4);
    const staff = added.page.score.parts[1]?.staves[0];
    const slots = staff?.bars[0]?.voices;
    expect(slots?.map(({ voice }) => voice)).toEqual([1, 4]);
    expect(seen).toEqual([expect.objectContaining({ action: { do: "addVoice", staff: staff?.staff, voice: 4 } })]);
    expect(await voice(4).getAttribute("aria-current")).toBe("true");
    expect(await voice(4).textContent()).toBe("4");
    expect(await window.hasFocus()).toBe(true);
    await window.press("ArrowDown");
    const written = await window.change("7", "Enter");
    const notes = written.page.score.parts[1]?.staves[0]?.bars[0]?.voices.flatMap(({ voice, cells }) =>
      cells.flatMap((cell) =>
        cell.kind === "notes" ? cell.notes.map(({ note, stop }) => ({ voice, note, stop })) : [],
      ),
    );
    expect(notes).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ voice: 1, stop: { string: 1, fret: 0 } }),
        expect.objectContaining({ voice: 4, stop: { string: 2, fret: 7 } }),
      ]),
    );
    expect(new Set(notes?.map(({ note }) => note)).size).toBe(notes?.length);
    expect(await window.text()).toContain("string 2 fret 7");

    await voice(1).click();
    await window.settle();
    expect(await voice(1).getAttribute("aria-current")).toBe("true");
    await voice(4).click();
    await window.settle();
    expect(await voice(4).getAttribute("aria-current")).toBe("true");
    expect(seen.map(({ action }) => action.do)).toEqual(["addVoice", "edit"]);

    const undoNote = await window.change(window.shortcuts.undo);
    expect(undoNote.page.voice).toBe(4);
    const undoSlot = await window.change(window.shortcuts.undo);
    expect(undoSlot.page.voice).toBe(1);
    expect(await voice(4).textContent()).toContain("+");
    const redoSlot = await window.change(window.shortcuts.redo);
    expect(redoSlot.page.score.parts[1]?.staves[0]?.bars[0]?.voices.map(({ voice }) => voice)).toEqual([1, 4]);
    await currentVoice(window, 4);
    const redoNote = await window.change(window.shortcuts.redo);
    expect(redoNote.page.voice).toBe(4);
    expect(await window.text()).toContain("string 2 fret 7");

    const original = tones(redoNote.page, 2, 4);
    expect(original).toEqual(tones(written.page, 2, 4));
    const originalDocument = redoNote.page.score.session;
    const tabs = page.getByRole("tablist", { name: "Open scores", exact: true });
    const initialTab = tabs.locator(`[data-document="${originalDocument}"]`);
    await button(window, "Save project").click();
    const libraryButton = button(window, /^Project library, Project \d+ · Saved$/u);
    await libraryButton.waitFor();
    await button(window, "New score").click();
    await window.settle();
    await currentVoice(window, 1);
    expect(await voice(4).textContent()).toContain("+");
    await initialTab.click();
    await window.settle();
    await currentVoice(window, 4);
    await libraryButton.click();
    await button(window, "Close project…").click();
    await button(window, /^Project library, Unsaved score/u).click();
    const [opened] = await Promise.all([
      page.waitForResponse(
        (response) =>
          response.url().endsWith("/session") &&
          response.request().postDataJSON().call === "project" &&
          response.request().postDataJSON().action === "open",
      ),
      button(window, /^Open Project \d+$/u).click(),
    ]);
    const { ok: reopened } = (await opened.json()) as { ok: ProjectResult };
    if (reopened.kind !== "opened") throw new Error("Missing reopened project.");
    await window.settle();
    expect(reopened.page.score.session).not.toBe(originalDocument);
    expect(reopened.page.canUndo).toBe(false);
    const reopenedTones = tones(reopened.page, 2, 4);
    expect(reopenedTones?.map(({ stop }) => stop)).toEqual(original?.map(({ stop }) => stop));
    expect(reopenedTones?.every(({ note }) => note.startsWith(reopened.page.score.session))).toBe(true);
    await trackTwo(window);
    await voice(4).click();
    await currentVoice(window, 4);
    await window.click((await window.frets()).find(({ text }) => text === "7"));
    expect(await window.text()).toContain("string 2 fret 7");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("foreign notation and TAB heads cannot edit a pending fret or select a range", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await trackTwo(window);
    await addVoice(window, 4);
    await window.press("ArrowDown");
    await window.change("7", "Enter");
    await window.press(window.shortcuts.zoomIn);
    const foreignTab = (await window.frets()).find(({ text }) => text === "7");
    const foreignHead = await window.headOf("7");
    if (!foreignTab || !foreignHead) throw new Error("Missing the Voice 4 glyphs.");
    await window.click(foreignTab);
    expect(await window.text()).toContain("string 2 fret 7");
    expect(await window.boxes("selection")).toHaveLength(2);
    await window.click(foreignHead);
    expect(await window.text()).toContain("string 2 fret 7");
    expect(await window.boxes("selection")).toHaveLength(2);
    await voice(window, 1).click();
    await currentVoice(window, 1);
    const calls = collect(window);

    await window.press(window.shortcuts.tab, "2");
    const position = await window.text();
    const typed = page.locator(".caret");
    expect(await typed.innerText()).toBe("2");
    expect(await voice(window, 4).isDisabled()).toBe(true);
    await window.click(foreignTab);
    expect(await window.text()).toBe(position);
    expect(await typed.innerText()).toBe("2");
    await window.press("Escape");

    const ownTab = (await window.frets()).find(({ text }) => text === "0");
    if (!ownTab) throw new Error("Missing the Voice 1 glyph.");
    const { mouse } = page;
    await mouse.move(foreignHead.x, foreignHead.y);
    await mouse.down();
    await mouse.move(ownTab.x, ownTab.y, { steps: 4 });
    await mouse.up();
    expect(await page.getByRole("status", { name: "Beat selection scope", exact: true }).count()).toBe(0);
    await currentVoice(window, 1);

    await sheet(window).focus();
    await window.press(window.shortcuts.extendBars);
    const barScope = page.getByRole("status", { name: "Bar action scope", exact: true });
    const scope = await barScope.innerText();
    expect(scope).toContain("Selected bars 1–2");
    await page.keyboard.down("Shift");
    await mouse.click(foreignHead.x, foreignHead.y);
    await page.keyboard.up("Shift");
    expect(await barScope.innerText()).toBe(scope);
    await mouse.click(foreignTab.x, foreignTab.y, { button: "right" });
    expect(await page.getByRole("menu").count()).toBe(0);
    expect(await barScope.innerText()).toBe(scope);
    expect(calls.filter(({ call }) => call === "submit" || call === "read")).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a held pointer and a delayed voice read reserve input until the acknowledged lane is ready", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  let release = () => {};
  try {
    await window.choose("guitarDuo");
    await trackTwo(window);
    await addVoice(window, 4);
    await voice(window, 1).click();
    await currentVoice(window, 1);
    await window.settle();
    const calls = collect(window);
    const ownTab = (await window.frets()).find(({ text }) => text === "0");
    if (!ownTab) throw new Error("Missing the Voice 1 glyph.");

    await page.mouse.move(ownTab.x, ownTab.y);
    await page.mouse.down();
    for (const control of [voice(window, 4), button(window, "Track actions"), button(window, "Edit capo")]) {
      expect(await control.isDisabled()).toBe(true);
      await control.evaluate((element: HTMLButtonElement) => element.click());
    }
    await button(window, "Edit capo").focus();
    await page.keyboard.press("Enter");
    expect(await page.locator("dialog[open]").count()).toBe(0);
    await page.mouse.move(ownTab.x + 18, ownTab.y);
    await page.mouse.up();
    expect(calls.filter(({ call }) => call === "submit" || call === "read")).toEqual([]);
    await expect.poll(() => voice(window, 4).isEnabled()).toBe(true);

    const waiting = new Promise<void>((resolve) => {
      release = resolve;
    });
    let signalRead = () => {};
    const entered = new Promise<void>((resolve) => {
      signalRead = resolve;
    });
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request.call === "read" && request.page.voice === 4) {
        const response = await route.fetch();
        signalRead();
        await waiting;
        await route.fulfill({ response });
      } else {
        await route.continue();
      }
    });
    await voice(window, 4).click();
    await entered;
    expect(await voice(window, 1).getAttribute("aria-current")).toBe("true");
    for (const control of [voice(window, 2), button(window, "Track actions"), button(window, "Edit capo")]) {
      expect(await control.isDisabled()).toBe(true);
      await control.evaluate((element: HTMLButtonElement) => element.click());
    }
    await sheet(window).focus();
    await page.keyboard.press("7");
    await page.keyboard.press("Enter");
    const bar = page.getByRole("textbox", { name: "Bar", exact: true });
    await bar.focus();
    release();
    await currentVoice(window, 4);
    await window.settle();
    expect(await bar.evaluate((element) => element === document.activeElement)).toBe(true);
    expect(calls.filter(({ call }) => call === "submit")).toEqual([]);
    expect(calls.filter(({ call }) => call === "read")).toHaveLength(1);
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await page.close();
  }
});

test("the imported guitar keeps its source voices and a piano offers no guitar actions", async () => {
  const window = await desk.open({ width: 1024, height: 800 });
  const { page } = window;
  try {
    await window.choose("piano");
    if (!(await voice(window, 4).isVisible())) await window.togglePane("Editing palette");
    expect(await voice(window, 4).isDisabled()).toBe(true);
    expect(await voice(window, 4).textContent()).toBe("4");
    if (!(await page.getByRole("tabpanel", { name: "Track", exact: true }).isVisible()))
      await window.togglePane("Inspector");
    expect(await button(window, "Track actions").count()).toBe(0);
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
    await chooser.setFiles(fileURLToPath(new URL("../../../tests/fixtures/import/tracks/duo.gp", import.meta.url)));
    await button(window, "Open imported score").click();
    await window.settle();
    if (!(await voice(window, 4).isVisible())) await window.togglePane("Editing palette");
    const added = await addVoice(window, 4);
    expect(added.page.score.parts).toHaveLength(2);
    expect(tones(added.page, 1, 4)).toEqual([]);
    expect(tones(added.page, 1, 1)?.length).toBeGreaterThan(0);
    await window.press(window.shortcuts.zoomIn, window.shortcuts.zoomIn, window.shortcuts.zoomIn);
    expect(await window.size()).toBe("200 %");
    expect(await voice(window, 4).getAttribute("aria-current")).toBe("true");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(1024);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

async function staffSigns(window: Window, codes: number[]) {
  return window.page.locator(".drawing svg text").evaluateAll(
    (texts, codes) =>
      texts.flatMap((element) => {
        if (!(element instanceof SVGTextElement) || !codes.includes(element.textContent.codePointAt(0) ?? 0)) return [];
        const matrix = element.getScreenCTM();
        const left = element.getStartPositionOfChar(0).matrixTransform(matrix ?? undefined);
        const right = element.getEndPositionOfChar(0).matrixTransform(matrix ?? undefined);
        return [{ x: (left.x + right.x) / 2, y: left.y, code: element.textContent.codePointAt(0) }];
      }),
    codes,
  );
}

test("a foreign rest and both dots leave a pending fret in its own voice", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await addVoice(window, 4);
    await window.press("ArrowRight");
    await window.change("r");
    const doubleDot = button(window, "Double-dotted");
    const [changed] = await Promise.all([
      page.waitForResponse(
        (response) => response.url().endsWith("/session") && response.request().postDataJSON().call === "submit",
      ),
      doubleDot.click(),
    ]);
    const { ok } = (await changed.json()) as { ok: Submitted };
    expect(ok.reply.result).toBe("done");
    await window.settle();
    const [body] = await staffSigns(window, [0xe4e5]);
    const dots = await staffSigns(window, [0xe1e7]);
    if (!body) throw new Error("Missing the drawn quarter rest.");
    expect(dots).toHaveLength(2);
    await window.click(body);
    expect(await window.text()).toMatch(/beat 2,.*quarter.*rest/);

    await voice(window, 1).click();
    await currentVoice(window, 1);
    await window.press("ArrowLeft", "2");
    const original = await window.text();
    const caret = page.locator(".caret");
    const calls = collect(window);
    for (const sign of [body, ...dots]) {
      await window.click(sign);
      expect(calls.filter(({ call }) => call === "submit" || call === "read")).toEqual([]);
      expect(await window.text()).toBe(original);
      expect(await caret.innerText()).toBe("2");
    }
    await window.press("Escape");
    await window.press(window.shortcuts.extendBars);
    const scope = page.getByRole("status", { name: "Bar action scope", exact: true });
    const selection = await scope.innerText();
    expect(selection).toContain("Selected bars 1–2");
    await page.keyboard.down("Shift");
    await page.mouse.click(body.x, body.y);
    await page.keyboard.up("Shift");
    await page.mouse.click(body.x, body.y, { button: "right" });
    expect(await scope.innerText()).toBe(selection);
    expect(await page.getByRole("menu").count()).toBe(0);
    await window.press("Escape");
    await window.click({ x: body.x, y: body.y + 22 });
    expect(await window.text()).toMatch(/beat 2,.*empty/);
    expect(calls.filter(({ call }) => call === "submit" || call === "read")).toEqual([]);

    const drag = async (from: { x: number; y: number }, to: { x: number; y: number }) => {
      await page.mouse.move(from.x, from.y);
      await page.mouse.down();
      await page.mouse.move(to.x, to.y, { steps: 4 });
      await page.mouse.up();
      await window.settle();
    };
    await window.press(window.shortcuts.tab, "ArrowRight");
    await window.change("0");
    const note = await window.headOf("0");
    const [foreignRest] = await staffSigns(window, [0xe4e5]);
    if (!note || !foreignRest) throw new Error("Missing drag targets.");
    calls.length = 0;
    const beats = page.getByRole("status", { name: "Beat selection scope", exact: true });
    await drag(foreignRest, note);
    await drag(note, foreignRest);
    expect(await beats.count()).toBe(0);
    expect(calls.filter(({ call }) => call === "submit" || call === "read")).toEqual([]);

    await voice(window, 4).click();
    await currentVoice(window, 4);
    await window.goTo(1);
    await button(window, "Quarter").click();
    await sheet(window).focus();
    await window.press(window.shortcuts.tab);
    const written = await window.change("3", "Enter");
    expect(written.reply.result).toBe("done");
    const ownedNote = (await window.frets()).find(({ text }) => text === "3");
    const [ownedRest] = await staffSigns(window, [0xe4e5]);
    if (!ownedNote || !ownedRest) throw new Error("Missing active Voice 4 drag targets.");
    await drag(ownedRest, ownedNote);
    expect(await beats.innerText()).toContain("Voice 4");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("the active voice owns a real overlapping rest and note head", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.change("r");
    await addVoice(window, 4);
    await window.press("ArrowDown");
    await window.change("0");
    const head = await window.headOf("0");
    const [body] = await staffSigns(window, [0xe4e5]);
    if (!head || !body) throw new Error("Missing the overlapping painted signs.");
    expect(Math.abs(head.x - body.x)).toBeLessThan(2);
    expect(Math.abs(head.y - body.y)).toBeLessThan(10);
    await window.press("ArrowRight");
    const calls = collect(window);
    await window.click(head);
    expect(await window.text()).toMatch(/beat 1,.*string 2 fret 0/);
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(calls.filter(({ call }) => call === "submit")).toEqual([]);

    await voice(window, 1).click();
    await currentVoice(window, 1);
    await window.press("ArrowRight");
    expect(await window.text()).toMatch(/beat 2,.*empty/);
    await window.click(head);
    expect(await window.text()).toMatch(/beat 1,.*quarter rest/);
    expect(await window.boxes("selection")).toHaveLength(0);
    expect(calls.filter(({ call }) => call === "submit")).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
