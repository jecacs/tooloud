import { type ChildProcess, spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { type Browser, type Page as ChromePage, chromium, type Response } from "playwright-core";
import { expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { ImportAccepted, Page, ProjectResult } from "../src/session/protocol.ts";
import { type Window as EditorWindow, openWindow } from "./chrome.ts";

const desktop = fileURLToPath(new URL("..", import.meta.url));
const guitar = fileURLToPath(new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url));

declare global {
  interface Window {
    songAudio: { time: number; frequencies: number[]; contexts: number };
  }
}

/** Real Player and Rust messages, with the output graph observed at its browser boundary. */
function mockOutput(): void {
  const output = { time: 0, frequencies: [] as number[], contexts: 0 };
  window.songAudio = output;
  const noop = () => {};
  class SilentContext {
    sampleRate = 48000;
    state = "suspended";
    destination = {};
    get currentTime() {
      return output.time;
    }
    constructor() {
      output.time = 0;
      output.contexts += 1;
    }
    async resume() {
      this.state = "running";
    }
    async close() {
      this.state = "closed";
      output.contexts -= 1;
    }
    createChannelMerger() {
      return { connect() {}, disconnect() {} };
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
      const frequency = { value: 0 };
      return {
        frequency,
        connect: noop,
        disconnect: noop,
        start: () => output.frequencies.push(frequency.value),
        stop: noop,
      };
    }
  }
  Object.defineProperty(globalThis, "AudioContext", { value: SilentContext });
}

function waitCall(page: ChromePage, name: string, action?: string): Promise<Response> {
  return page.waitForResponse((response) => {
    const path = new URL(response.url()).pathname;
    if (path !== "/session" && path !== "/session/import") return false;
    const body = response.request().postDataJSON();
    return body.call === name && (action === undefined || body.action === action);
  });
}

async function ok<T>(response: Response): Promise<T> {
  const answer = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in answer) throw new Error(answer.error.message);
  return answer.ok;
}

const button = (page: ChromePage, name: string | RegExp) => page.getByRole("button", { name, exact: true });
const frequencies = (page: ChromePage) => page.evaluate(() => window.songAudio.frequencies);
const noteOf = (page: Page) =>
  page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells.find((cell) => cell.kind === "notes")?.notes[0];

async function preview(window: EditorWindow, key: number, frequency: number, useSpace = false): Promise<Preview> {
  const { page } = window;
  const count = (await frequencies(page)).length;
  const [reply] = await Promise.all([
    waitCall(page, "preview"),
    useSpace ? window.press("Space") : button(page, "Play MIDI preview").click(),
  ]);
  const plan = await ok<Preview>(reply);
  expect(plan).toMatchObject({
    rate: 48000,
    endFrame: 96000,
    holds: [{ key, start: 0, end: 24000 }],
    bars: [{ number: 1, start: 0, end: 96000 }],
  });
  await expect.poll(async () => (await frequencies(page)).length).toBe(count + 1);
  expect((await frequencies(page)).at(-1)).toBeCloseTo(frequency, 2);
  return plan;
}

async function stop(desk: EditorWindow): Promise<void> {
  await button(desk.page, "Stop MIDI preview").click();
  await button(desk.page, "Play MIDI preview").waitFor();
  expect(await desk.page.evaluate(() => window.songAudio.contexts)).toBe(0);
}

async function list(page: ChromePage): Promise<void> {
  const trigger = button(page, /^Project library,/);
  if ((await trigger.getAttribute("aria-expanded")) !== "true") await trigger.click();
  await button(page, "Open Project 1").waitFor();
}

function startServer(): { child: ChildProcess; address: Promise<string>; exited: Promise<void> } {
  // Node's event loop stays alive until every session-stdio child exits after Vite closes its input.
  const child = spawn(
    process.execPath,
    [
      "--input-type=module",
      "-e",
      `import { createServer } from "vite";
        const server = await createServer({ root: process.argv[1], server: { port: 5300, strictPort: false }, logLevel: "error" });
        await server.listen();
        process.send(server.resolvedUrls.local[0]);
        process.once("message", async () => {
          await server.close();
          process.disconnect();
        });`,
      desktop,
    ],
    { stdio: ["ignore", "inherit", "inherit", "ipc"] },
  );
  const exited = new Promise<void>((resolve) => child.once("close", () => resolve()));
  const address = new Promise<string>((resolve, reject) => {
    child.once("message", (value) => resolve(String(value)));
    child.once("error", reject);
    child.once("close", (code) => reject(new Error(`The preview server ended during startup (${code}).`)));
  });
  return { child, address, exited };
}

test("a linked edit plays and survives Save, restart and checked recovery", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-song-chrome-"));
  const previous = process.env.TOO_LOUD_PREVIEW_LIBRARY;
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  let server: ReturnType<typeof startServer> | undefined;
  let browser: Browser | undefined;
  const start = async (size: { width: number; height: number }) => {
    server = startServer();
    const address = await server.address;
    browser = await chromium.launch({ channel: "chrome" });
    const running = browser;
    return openWindow(
      {
        newPage: async (options) => {
          const page = await running.newPage(options);
          await page.addInitScript(mockOutput);
          return page;
        },
      },
      address,
      size,
    );
  };
  const stopPreview = async () => {
    try {
      await browser?.close();
    } finally {
      if (server?.child.connected) server.child.send("close", () => {});
      await server?.exited;
      browser = undefined;
      server = undefined;
    }
  };

  try {
    let desk = await start({ width: 1280, height: 800 });
    let { page } = desk;
    expect(await page.locator("header").evaluate((head) => head.clientHeight)).toBeLessThan(62);
    await button(page, /^Project library, Unsaved score/).waitFor();
    const [blankPreview] = await Promise.all([waitCall(page, "preview"), button(page, "Play MIDI preview").click()]);
    expect(await blankPreview.json()).toMatchObject({
      error: { message: expect.stringMatching(/note|empty|silent/i) },
    });
    await page.locator(".song-feedback[role=alert]").waitFor();
    await button(page, "Play MIDI preview").waitFor();
    expect(await frequencies(page)).toEqual([]);

    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(page, "Import score…").click()]);
    await chooser.setFiles(guitar);
    const [accepted] = await Promise.all([waitCall(page, "importAccept"), button(page, "Open imported score").click()]);
    const opened = (await ok<ImportAccepted>(accepted)).page;
    if (!opened) throw new Error("The accepted import did not produce a score");
    await desk.settle();
    const original = noteOf(opened);
    expect(original?.midi).toBe(64);
    await preview(desk, 64, 329.628);
    await stop(desk);

    await desk.press("ArrowRight");
    await desk.click((await desk.frets())[0]);
    expect(await desk.marks("selection")).toHaveLength(2);
    const changed = await desk.change("2", "Enter");
    expect(noteOf(changed.page)).toMatchObject({
      note: original?.note,
      stop: { string: 1, fret: 2 },
      written: { step: "F", alteration: 1, octave: 5 },
      sounding: { step: "F", alteration: 1, octave: 4 },
      midi: 66,
    });
    const editedPlan = await preview(desk, 66, 369.994, true);
    expect(editedPlan.revision).toBe(changed.page.score.revision);
    await desk.change(desk.shortcuts.undo);
    await button(page, "Play MIDI preview").waitFor();
    expect(await page.evaluate(() => window.songAudio.contexts)).toBe(0);
    await preview(desk, 64, 329.628);
    await stop(desk);
    const redone = await desk.change(desk.shortcuts.redo);
    expect(noteOf(redone.page)?.note).toBe(original?.note);
    await button(page, "Loop bar").click();
    const loop = page.getByRole("progressbar", { name: "Preview bar progress" });
    await preview(desk, 66, 369.994);
    await page.evaluate(() => {
      window.songAudio.time = 0.75;
    });
    await expect.poll(() => loop.evaluate((meter) => (meter as HTMLProgressElement).value)).toBeGreaterThan(0.3);
    const caret = await desk.text();
    const count = (await frequencies(page)).length;
    await page.evaluate(() => {
      window.songAudio.time = 1.95;
    });
    await expect.poll(async () => (await frequencies(page)).length).toBe(count + 1);
    expect((await frequencies(page)).at(-1)).toBeCloseTo(369.994, 2);
    await page.evaluate(() => {
      window.songAudio.time = 2.2;
    });
    await expect.poll(() => loop.evaluate((meter) => (meter as HTMLProgressElement).value)).toBeLessThan(0.1);
    expect(await page.locator(".playback-bar").innerText()).toBe("Bar 1");
    expect(await desk.text()).toBe(caret);
    await stop(desk);

    const field = page.getByLabel("Bar", { exact: true });
    await field.fill("001");
    const [saved] = await Promise.all([waitCall(page, "project", "save"), button(page, "Save project").click()]);
    expect(await ok<ProjectResult>(saved)).toEqual({
      kind: "saved",
      project: { id: "1", dirty: false },
      version: expect.stringMatching(/^[0-9a-f]{48}$/),
    });
    await button(page, /^Project library, Project 1 · Saved/).waitFor();
    expect(await field.inputValue()).toBe("001");
    expect(await field.evaluate((input) => document.activeElement === input)).toBe(true);
    expect(await desk.marks("selection")).toHaveLength(2);
    expect(await button(page, "Undo").isEnabled()).toBe(true);
    await stopPreview();

    desk = await start({ width: 720, height: 480 });
    page = desk.page;
    expect(await page.locator("main").evaluate((paper) => paper.clientHeight)).toBeGreaterThan(300);
    await list(page);
    const [reopened] = await Promise.all([waitCall(page, "project", "open"), button(page, "Open Project 1").click()]);
    const result = await ok<ProjectResult>(reopened);
    if (result.kind !== "opened") throw new Error("The saved score did not reopen cleanly");
    expect(result.page.score.session).not.toBe(redone.page.score.session);
    expect(noteOf(result.page)).toMatchObject({ midi: 66, stop: { string: 1, fret: 2 } });
    expect(noteOf(result.page)?.note).not.toBe(original?.note);
    expect(await button(page, "Undo").isDisabled()).toBe(true);
    expect(await button(page, "Redo").isDisabled()).toBe(true);
    await expect.poll(() => desk.hasFocus()).toBe(true);
    await preview(desk, 66, 369.994, true);
    const tabs = page.getByRole("tablist", { name: "Open scores", exact: true });
    const projectTab = tabs.locator(`[data-document="${result.page.score.session}"]`);
    const blankTab = tabs.getByRole("tab", { name: "Guitar", exact: true });
    const beforeSwitch = (await frequencies(page)).length;
    await blankTab.click();
    await desk.settle();
    expect(await blankTab.getAttribute("aria-selected")).toBe("true");
    expect(await button(page, "Play MIDI preview").count()).toBe(1);
    expect(await page.evaluate(() => window.songAudio.contexts)).toBe(0);
    await projectTab.click();
    await desk.settle();
    expect(await button(page, "Play MIDI preview").count()).toBe(1);
    expect(await page.evaluate(() => window.songAudio.contexts)).toBe(0);
    expect(await frequencies(page)).toHaveLength(beforeSwitch);

    const dirty = await desk.change("4");
    expect(noteOf(dirty.page)?.midi).toBe(68);
    await button(page, /^Project library, Project 1 · Edited/).waitFor();
    await blankTab.click();
    await desk.settle();
    await list(page);
    const [existing] = await Promise.all([waitCall(page, "project", "open"), button(page, "Open Project 1").click()]);
    expect(await ok(existing)).toEqual({ kind: "existing", id: "1", session: dirty.page.score.session });
    await desk.settle();
    expect(await tabs.getByRole("tab").count()).toBe(2);
    expect(await projectTab.getAttribute("aria-selected")).toBe("true");
    expect(await button(page, "Undo").isEnabled()).toBe(true);
    expect(await desk.text()).toContain("string 1 fret 4");
    await list(page);
    await button(page, "Close project…").click();
    const title = await projectTab.getAttribute("title");
    const closing = page.getByRole("dialog", { name: `Close ${title}?`, exact: true });
    await closing.getByRole("button", { name: "Cancel", exact: true }).click();
    await button(page, /^Project library, Project 1 · Edited/).waitFor();
    await stopPreview();

    desk = await start({ width: 1280, height: 800 });
    page = desk.page;
    await list(page);
    await button(page, "Open Project 1").click();
    await page.getByRole("dialog", { name: "Recover Project 1?" }).waitFor();
    await button(page, "Cancel").click();
    await page.getByRole("dialog").waitFor({ state: "hidden" });
    await button(page, /^Project library, Unsaved score/).waitFor();
    await button(page, "Open Project 1").click();
    const [recovered] = await Promise.all([waitCall(page, "project", "recover"), button(page, "Recover work").click()]);
    const recoveredResult = await ok<ProjectResult>(recovered);
    if (recoveredResult.kind !== "opened") throw new Error("The recovery decision did not open a fresh score");
    expect(noteOf(recoveredResult.page)?.midi).toBe(68);
    expect(recoveredResult.page).toMatchObject({ project: { id: "1", dirty: true }, canUndo: false, canRedo: false });
    await button(page, /^Project library, Project 1 · Edited/).waitFor();
    await expect.poll(() => desk.hasFocus()).toBe(true);
    const [saveKey] = await Promise.all([
      waitCall(page, "project", "save"),
      desk.press(`${desk.shortcuts.undo.split("+")[0]}+s`),
    ]);
    expect(await ok<ProjectResult>(saveKey)).toMatchObject({ kind: "saved", project: { id: "1", dirty: false } });
  } finally {
    try {
      await stopPreview();
    } finally {
      if (previous === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
      else process.env.TOO_LOUD_PREVIEW_LIBRARY = previous;
      await rm(library, { recursive: true, force: true });
    }
  }
});
