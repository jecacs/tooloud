import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Request, Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { Page, PageRequest, ProjectResult } from "../src/session/protocol.ts";
import { Desk, type Window as EditorWindow } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-document-safety-"));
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

const list = (window: EditorWindow) => window.page.getByRole("tablist", { name: "Open scores", exact: true });
const tab = (window: EditorWindow, session: string) => list(window).locator(`[data-document="${session}"]`);
const current = (window: EditorWindow) =>
  list(window).getByRole("tab", { selected: true }).getAttribute("data-document");
const ids = (window: EditorWindow) =>
  list(window)
    .getByRole("tab")
    .evaluateAll((nodes) => nodes.map((node) => node.getAttribute("data-document")));
const button = (window: EditorWindow, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const command = (window: EditorWindow, key: string) => `${window.shortcuts.undo.split("+")[0]}+${key}`;
const frets = async (window: EditorWindow) => (await window.frets()).map(({ text }) => text);

function calls(request: Request, call: string, action?: string) {
  if (new URL(request.url()).pathname !== "/session") return false;
  const body = request.postDataJSON();
  return body?.call === call && (action === undefined || body.action === action);
}

async function answer<T>(response: Pick<Response, "json">) {
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  return result.ok;
}

async function responseFor(window: EditorWindow, call: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => calls(response.request(), call, action)),
    run(),
  ]);
  return response;
}

async function addScore(window: EditorWindow) {
  const response = await responseFor(window, "open", () => button(window, "New score").click());
  const opened = await answer<Page>(response);
  await window.settle();
  expect(await current(window)).toBe(opened.score.session);
  return opened.score.session;
}

async function selectTab(window: EditorWindow, session: string) {
  await tab(window, session).click();
  await window.settle();
  expect(await current(window)).toBe(session);
}

async function openLibrary(window: EditorWindow) {
  const trigger = button(window, /^Project library,/u);
  if ((await trigger.getAttribute("aria-expanded")) !== "true") await trigger.click();
}

const closePrompt = (window: EditorWindow, title: string) =>
  window.page.getByRole("dialog", { name: `Close ${title}?`, exact: true });

function watch(window: EditorWindow, call: string) {
  const requests: Request[] = [];
  window.page.on("request", (request) => {
    if (calls(request, call)) requests.push(request);
  });
  return requests;
}

function gate() {
  let open = () => {};
  const wait = new Promise<void>((resolve) => {
    open = resolve;
  });
  return { wait, open };
}

test("dirty and pending input close safely, and cancelling a later close decision cancels the entire batch", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const projects = watch(window, "project");
    const a = (await window.change("5", "Enter")).page.score.session;
    const b = await addScore(window);
    expect((await window.change("7")).page.score.session).toBe(b);
    const c = await addScore(window);
    expect(await ids(window)).toEqual([a, b, c]);

    const score = page.getByRole("application", { name: "Score", exact: true });
    const scoreOrigin = await score.elementHandle();
    if (!scoreOrigin) throw new Error("Missing active score.");
    await score.focus();
    const inactive = tab(window, a);
    await inactive.hover();
    const closeA = button(window, "Close Guitar").and(inactive.locator("..").getByRole("button"));
    await closeA.click();
    const dialog = closePrompt(window, "Guitar");
    await dialog.waitFor();
    expect(
      await dialog
        .getByRole("button", { name: "Cancel", exact: true })
        .evaluate((node) => node === document.activeElement),
    ).toBe(true);
    expect(await current(window)).toBe(c);
    await window.press("Escape");
    await dialog.waitFor({ state: "hidden" });
    expect(await ids(window)).toEqual([a, b, c]);
    expect(await current(window)).toBe(c);
    expect(await scoreOrigin.evaluate((node) => node === document.activeElement)).toBe(true);
    await scoreOrigin.dispose();
    expect(projects).toEqual([]);

    await page.getByRole("application", { name: "Score", exact: true }).focus();
    await window.press("2");
    expect(await page.locator(".caret.typing").innerText()).toBe("2");
    await window.press(command(window, "w"));
    expect(await ids(window)).toEqual([a, b, c]);
    expect(await page.locator(".caret.typing").innerText()).toBe("2");
    expect(await page.getByText(/Enter.*Escape/iu).count()).toBeGreaterThan(0);
    expect(projects).toEqual([]);
    await window.press("Escape");

    await window.press(command(window, "Shift+w"));
    await dialog.getByRole("button", { name: "Discard and Close", exact: true }).click();
    // In a batch the next dialog can replace the first without a visible gap.
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    await dialog.waitFor({ state: "hidden" });
    expect(await ids(window)).toEqual([a, b, c]);
    expect(projects).toEqual([]);
    for (const [session, fret] of [
      [a, "5"],
      [b, "7"],
    ] as const) {
      await selectTab(window, session);
      expect(await frets(window)).toEqual([fret]);
      expect(await button(window, "Undo").isEnabled()).toBe(true);
    }

    const [blankResponse] = await Promise.all([
      page.waitForResponse((response) => calls(response.request(), "open")),
      (async () => {
        await window.press(command(window, "Shift+w"));
        const discard = dialog.getByRole("button", { name: "Discard and Close", exact: true });
        await discard.click();
        await discard.click();
      })(),
    ]);
    const blank = await answer<Page>(blankResponse);
    await window.settle();
    expect(await ids(window)).toEqual([blank.score.session]);
    expect(await current(window)).toBe(blank.score.session);
    expect(await frets(window)).toEqual([]);
    expect(projects.map((request) => request.postDataJSON())).toEqual([
      expect.objectContaining({ action: "closeProject", session: a, discard: true }),
      expect.objectContaining({ action: "closeProject", session: b, discard: true }),
      expect.objectContaining({ action: "closeProject", session: c, discard: false }),
    ]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a delayed Save stays on its issuing score, and two saved tabs reopen without a duplicate writer", async () => {
  const window = await desk.open();
  const { page } = window;
  const release = gate();
  try {
    const projects = watch(window, "project");
    const opens = watch(window, "open");
    const a = (await window.change("5", "Enter")).page;
    const b = await addScore(window);
    const editedB = (await window.change("7")).page;
    await selectTab(window, a.score.session);

    let held: { request: Request; result: ProjectResult } | undefined;
    await page.route("**/session", async (route) => {
      const request = route.request();
      if (held || !calls(request, "project", "save")) return route.continue();
      const response = await route.fetch();
      held = { request, result: await answer<ProjectResult>(response) };
      await release.wait;
      await route.fulfill({ response });
    });
    const firstSave = page.waitForResponse((response) => calls(response.request(), "project", "save"));
    await page.keyboard.press(command(window, "s"));
    await expect.poll(() => held?.result.kind).toBe("saved");
    expect(held?.request.postDataJSON()).toMatchObject({
      action: "save",
      session: a.score.session,
      revision: a.score.revision,
      operation: expect.stringMatching(/^[0-9a-f]{32}$/u),
    });
    expect(await button(window, "New score").isDisabled()).toBe(true);
    await page.keyboard.press(command(window, "n"));
    await page.keyboard.press("Control+Tab");
    expect(await current(window)).toBe(a.score.session);
    expect(await ids(window)).toEqual([a.score.session, b]);
    expect(projects.filter((request) => calls(request, "project", "save"))).toHaveLength(1);
    expect(opens).toHaveLength(1);

    release.open();
    const savedA = await answer<ProjectResult>(await firstSave);
    if (savedA.kind !== "saved") throw new Error("Missing Save receipt for A");
    await window.settle();
    expect(await tab(window, a.score.session).innerText()).toBe(`Project ${savedA.project.id}`);
    expect(await button(window, "Undo").isEnabled()).toBe(true);

    await selectTab(window, b);
    const saved = await responseFor(window, "project", () => window.press(command(window, "s")), "save");
    expect(saved.request().postDataJSON()).toMatchObject({
      action: "save",
      session: b,
      revision: editedB.score.revision,
      operation: expect.stringMatching(/^[0-9a-f]{32}$/u),
    });
    expect(saved.request().postDataJSON().operation).not.toBe(held?.request.postDataJSON().operation);
    const savedB = await answer<ProjectResult>(saved);
    if (savedB.kind !== "saved") throw new Error("Missing Save receipt for B");
    expect(savedA.project.id).not.toBe(savedB.project.id);
    expect(await current(window)).toBe(b);
    expect(await frets(window)).toEqual(["7"]);

    await selectTab(window, a.score.session);
    const newerA = (await window.change("8")).page;
    expect(newerA.project).toEqual({ id: savedA.project.id, dirty: true });
    await selectTab(window, b);
    await openLibrary(window);
    const existing = await responseFor(
      window,
      "project",
      () => button(window, `Open Project ${savedA.project.id}`).click(),
      "open",
    );
    expect(existing.request().postDataJSON()).toMatchObject({ session: b, id: savedA.project.id });
    expect(await answer(existing)).toEqual({ kind: "existing", id: savedA.project.id, session: a.score.session });
    await window.settle();
    expect(await ids(window)).toEqual([a.score.session, b]);
    expect(await current(window)).toBe(a.score.session);
    expect(await frets(window)).toEqual(["8"]);
    const undone = await window.change(window.shortcuts.undo);
    expect(undone.page.score.session).toBe(a.score.session);
    expect(await frets(window)).toEqual(["5"]);
    expect(projects.filter((request) => calls(request, "project", "save"))).toHaveLength(2);
    expect(opens).toHaveLength(1);
    expect(window.complaints).toEqual([]);
  } finally {
    release.open();
    await page.close();
  }
});

test("failed Save never authorizes close, and confirmed close releases the session and writer", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const a = (await window.change("5", "Enter")).page;
    const b = await addScore(window);
    await selectTab(window, a.score.session);

    // Refuse the first Save at the protocol boundary without making a storage write.
    const fault = "The project action could not be confirmed. Simulated storage failure.";
    let refused = false;
    await page.route("**/session", async (route) => {
      if (refused || !calls(route.request(), "project", "save")) return route.continue();
      refused = true;
      await route.fulfill({ json: { error: { reason: "projectStorageFailed", message: fault } } });
    });
    const projects = watch(window, "project");
    const dialog = closePrompt(window, "Guitar");
    await window.press(command(window, "w"));
    const failed = await responseFor(
      window,
      "project",
      () => dialog.getByRole("button", { name: "Save", exact: true }).click(),
      "save",
    );
    expect(failed.request().postDataJSON()).toMatchObject({
      action: "save",
      session: a.score.session,
      revision: a.score.revision,
    });
    expect(await failed.json()).toEqual({ error: { reason: "projectStorageFailed", message: fault } });
    await window.settle();
    expect(await page.getByText(fault, { exact: true }).count()).toBe(1);
    expect(await ids(window)).toEqual([a.score.session, b]);
    expect(await current(window)).toBe(a.score.session);
    expect(await frets(window)).toEqual(["5"]);
    expect(await button(window, "Undo").isEnabled()).toBe(true);
    expect(projects.map((request) => request.postDataJSON().action)).toEqual(["save"]);

    await window.press(command(window, "w"));
    const [savedResponse, closedResponse] = await Promise.all([
      page.waitForResponse((response) => calls(response.request(), "project", "save")),
      responseFor(
        window,
        "project",
        () => dialog.getByRole("button", { name: "Save", exact: true }).click(),
        "closeProject",
      ),
    ]);
    const saved = await answer<ProjectResult>(savedResponse);
    if (saved.kind !== "saved") throw new Error("Missing retried Save receipt");
    expect(closedResponse.request().postDataJSON()).toMatchObject({
      action: "closeProject",
      session: a.score.session,
      discard: false,
    });
    expect(await answer(closedResponse)).toEqual({ kind: "closed", session: a.score.session });
    await window.settle();
    expect(await ids(window)).toEqual([b]);
    expect(await current(window)).toBe(b);

    const client = (await closedResponse.request().allHeaders())["x-client"];
    if (!client) throw new Error("The confirmed close must name the existing preview client");
    const read: PageRequest = {
      first: 1,
      count: 8,
      step: { base: "quarter", dots: 0, tuplet: null },
      staff: null,
      voice: 1,
      caret: null,
    };
    const retired = await page.request.post(closedResponse.url(), {
      headers: { "x-client": client },
      data: { call: "read", session: a.score.session, page: read },
    });
    expect(await retired.json()).toMatchObject({ error: { reason: "closedSession" } });

    await openLibrary(window);
    const reopened = await answer<ProjectResult>(
      await responseFor(window, "project", () => button(window, `Open Project ${saved.project.id}`).click(), "open"),
    );
    if (reopened.kind !== "opened") throw new Error("The retired writer did not release its saved score");
    await window.settle();
    expect(reopened.page.score.session).not.toBe(a.score.session);
    expect(reopened.page).toMatchObject({ canUndo: false, project: { id: saved.project.id, dirty: false } });
    expect(await current(window)).toBe(reopened.page.score.session);
    expect(await ids(window)).toEqual([b, reopened.page.score.session]);
    expect(await frets(window)).toEqual(["5"]);
    expect(await button(window, "Undo").isDisabled()).toBe(true);
    expect(projects.filter((request) => calls(request, "project", "save"))).toHaveLength(2);
    expect(projects.filter((request) => calls(request, "project", "closeProject"))).toHaveLength(1);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("keyboard context Save and a refused New score restore the invoking tab focus", async () => {
  const window = await desk.open();
  const { page } = window;
  const release = gate();
  try {
    const { page: edited } = await window.change("5", "Enter");
    const id = edited.score.session;
    const origin = tab(window, id);
    const hasFocus = () => origin.evaluate((node) => node === document.activeElement);
    const refuseOpen = "The open operation is already bound to another request.";
    let saveReady: ProjectResult | undefined;
    await page.route("**/session", async (route) => {
      const request = route.request();
      if (calls(request, "open")) {
        await route.fulfill({ json: { error: { reason: "operationConflict", message: refuseOpen } } });
      } else if (calls(request, "project", "save")) {
        const response = await route.fetch();
        saveReady = await answer<ProjectResult>(response);
        await release.wait;
        await route.fulfill({ response });
      } else {
        await route.continue();
      }
    });
    const projectCalls = watch(window, "project");
    await origin.focus();
    await window.press("Shift+F10");
    const menu = page.getByRole("menu");
    const save = menu.getByRole("menuitem", { name: "Save", exact: true });
    expect(await save.evaluate((node) => node === document.activeElement)).toBe(true);

    const response = await responseFor(
      window,
      "project",
      async () => {
        await page.keyboard.press("Enter");
        await expect.poll(() => saveReady?.kind).toBe("saved");
        expect(await menu.count()).toBe(0);
        expect(await current(window)).toBe(id);
        expect(await ids(window)).toEqual([id]);
        expect(await button(window, "New score").isDisabled()).toBe(true);
        release.open();
      },
      "save",
    );
    expect(response.request().postDataJSON()).toMatchObject({
      action: "save",
      session: id,
      revision: edited.score.revision,
    });
    expect(await answer<ProjectResult>(response)).toEqual(saveReady);
    await window.settle();
    await expect.poll(hasFocus).toBe(true);
    expect(projectCalls.filter((request) => calls(request, "project", "save"))).toHaveLength(1);
    expect(await frets(window)).toEqual(["5"]);

    const refused = await responseFor(window, "open", () => page.keyboard.press(command(window, "n")));
    expect(refused.request().postDataJSON()).toMatchObject({
      score: "guitar",
      documentOperation: expect.stringMatching(/^[0-9a-f]{32}$/u),
    });
    expect(await refused.json()).toMatchObject({ error: { reason: "operationConflict" } });
    await window.settle();
    expect(await page.getByRole("alert").filter({ hasText: refuseOpen }).count()).toBe(1);
    expect(await current(window)).toBe(id);
    expect(await ids(window)).toEqual([id]);
    await expect.poll(hasFocus).toBe(true);
    expect(await frets(window)).toEqual(["5"]);
    expect(await button(window, "Undo").isEnabled()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    release.open();
    await page.close();
  }
});

declare global {
  interface Window {
    documentPreview: { created: number; resumed: number; closed: number; graphs: number };
  }
}

test("switching away from a starting preview disposes the context before its late reply", async () => {
  const window = await desk.open();
  const { page } = window;
  const release = gate();
  try {
    const a = (await window.change("5", "Enter")).page;
    const b = await addScore(window);
    await selectTab(window, a.score.session);
    await page.evaluate(() => {
      const output = { created: 0, resumed: 0, closed: 0, graphs: 0 };
      globalThis.window.documentPreview = output;
      class OfflinePreview extends OfflineAudioContext {
        private phase: AudioContextState = "suspended";

        constructor() {
          super(1, 48_000, 48_000);
          output.created += 1;
        }

        override get state() {
          return this.phase;
        }

        override async resume() {
          this.phase = "running";
          output.resumed += 1;
        }

        async close() {
          this.phase = "closed";
          output.closed += 1;
        }

        override createGain() {
          output.graphs += 1;
          return super.createGain();
        }
      }
      Object.defineProperty(globalThis, "AudioContext", { value: OfflinePreview });
    });
    const output = () => page.evaluate(() => globalThis.window.documentPreview);

    let pending: Preview | undefined;
    const previews = watch(window, "preview");
    await page.route("**/session", async (route) => {
      if (!calls(route.request(), "preview")) return route.continue();
      const response = await route.fetch();
      pending = await answer<Preview>(response);
      await release.wait;
      await route.fulfill({ response });
    });
    const delivery = await responseFor(window, "preview", async () => {
      await button(window, "Play MIDI preview").click();
      await expect.poll(() => pending?.session).toBe(a.score.session);
      expect(pending).toMatchObject({
        revision: a.score.revision,
        rate: 48_000,
        holds: [{ key: 69 }],
      });
      expect(previews.map((request) => request.postDataJSON())).toEqual([
        { call: "preview", session: a.score.session, revision: a.score.revision, rate: 48_000 },
      ]);
      expect(await output()).toEqual({ created: 1, resumed: 1, closed: 0, graphs: 0 });
      expect(await button(window, "Stop MIDI preview").count()).toBe(1);

      // Observe the active score and context disposal while the response is still held.
      await tab(window, b).click();
      expect(await current(window)).toBe(b);
      expect(await button(window, "Play MIDI preview").count()).toBe(1);
      expect(await output()).toEqual({ created: 1, resumed: 1, closed: 1, graphs: 0 });
      release.open();
    });
    expect(await answer<Preview>(delivery)).toEqual(pending);
    await window.settle();
    expect(await current(window)).toBe(b);
    expect(await output()).toEqual({ created: 1, resumed: 1, closed: 1, graphs: 0 });

    await selectTab(window, a.score.session);
    expect(await button(window, "Play MIDI preview").count()).toBe(1);
    expect(await button(window, "Stop MIDI preview").count()).toBe(0);
    expect(await output()).toEqual({ created: 1, resumed: 1, closed: 1, graphs: 0 });
    expect(await frets(window)).toEqual(["5"]);
    expect(previews).toHaveLength(1);
    expect(window.complaints).toEqual([]);
  } finally {
    release.open();
    await page.close();
  }
});

test("an expanded project library cannot take over a pending New score", async () => {
  const window = await desk.open();
  const { page } = window;
  const release = gate();
  try {
    await window.change("5", "Enter");
    const save = await responseFor(window, "project", () => button(window, "Save project").click(), "save");
    const result = await answer<ProjectResult>(save);
    if (result.kind !== "saved") throw new Error("Missing saved project.");
    await window.settle();
    await addScore(window);
    await openLibrary(window);
    const open = button(window, `Open Project ${result.project.id}`);
    await open.waitFor();
    expect(await open.isEnabled()).toBe(true);
    const projects = watch(window, "project");
    let pending: Page | undefined;
    await page.route("**/session", async (route) => {
      if (!calls(route.request(), "open")) return route.continue();
      const response = await route.fetch();
      pending = await answer<Page>(response);
      await release.wait;
      await route.fulfill({ response });
    });
    await page.keyboard.press(command(window, "n"));
    await expect.poll(() => pending?.score.session).toBeTruthy();
    expect(await open.isDisabled()).toBe(true);
    await open.evaluate((element) => (element as HTMLButtonElement).click());
    release.open();
    await window.settle();
    expect(await current(window)).toBe(pending?.score.session);
    expect(projects.filter((request) => calls(request, "project", "open"))).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    release.open();
    await page.close();
  }
});
