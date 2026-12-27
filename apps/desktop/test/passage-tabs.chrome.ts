import { randomUUID } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Request, Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportAccepted, Intent, Page, PageRequest, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-passage-tabs-"));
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

const command = (window: Window, key: string) => `${window.shortcuts.undo.split("+")[0]}+${key}`;
const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const tabs = (window: Window) => window.page.getByRole("tablist", { name: "Open scores", exact: true });
const tab = (window: Window, id: string) => tabs(window).locator(`[data-document="${id}"]`);
const current = (window: Window) => tabs(window).getByRole("tab", { selected: true }).getAttribute("data-document");
const frets = async (window: Window) => (await window.frets()).map(({ text }) => text);
const scope = (window: Window) => window.page.getByRole("status", { name: "Beat selection scope", exact: true });
const guitarFile = fileURLToPath(new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url));

function sessionCall(request: Request, call: string, action?: string) {
  if (new URL(request.url()).pathname !== "/session") return false;
  const body = request.postDataJSON();
  return body?.call === call && (action === undefined || body.action === action);
}

async function answer<T>(response: Pick<Response, "json">) {
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  return result.ok;
}

async function responseFor(window: Window, call: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => sessionCall(response.request(), call, action)),
    run(),
  ]);
  await window.settle();
  return response;
}

async function beat(window: Window, run: () => Promise<unknown>) {
  const response = await responseFor(window, "submit", run);
  const intent = response.request().postDataJSON().intent;
  expect(intent.action.do).toBe("beats");
  const result = await answer<Submitted & { beatClipboard?: { token: string; count: number } }>(response);
  return { ...result, intent, response };
}

async function activate(window: Window, id: string) {
  await tab(window, id).click();
  await window.settle();
  expect(await current(window)).toBe(id);
}

async function save(window: Window) {
  const response = await responseFor(window, "project", () => button(window, "Save project").click(), "save");
  const saved = await answer<ProjectResult>(response);
  if (saved.kind !== "saved") throw new Error("Missing Save receipt.");
  return saved.project.id;
}

async function openLibrary(window: Window) {
  const trigger = button(window, /^Project library,/u);
  if ((await trigger.getAttribute("aria-expanded")) !== "true") await trigger.click();
}

function nextRevision(page: Page) {
  return String(BigInt(page.score.revision) + 1n);
}

async function writeImportPassage(window: Window) {
  const first = await window.change("3");
  expect(first.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
  await expect.poll(() => frets(window)).toEqual(["3"]);
  await window.press("ArrowRight");
  const next = await window.change("5");
  expect(next.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
  expect(next.page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells.slice(0, 2)).toMatchObject([
    { onset: "0", kind: "notes", notes: [{ stop: { string: 1, fret: 3 } }] },
    { onset: "1", kind: "notes", notes: [{ stop: { string: 1, fret: 5 } }] },
  ]);
  await expect.poll(() => frets(window)).toEqual(["3", "5"]);
  await window.press("ArrowLeft");
  expect(await window.text()).toMatch(/beat 1, string 1: .*fret 3/);
  await window.press("Shift+ArrowRight");
  await window.page.locator('.beat-selection[data-view="tab"]').waitFor();
  await window.page.locator('.beat-selection[data-view="staff"]').waitFor();
  expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.2");
  return next.page;
}

async function importGuitar(window: Window) {
  const { page } = window;
  await page.getByLabel("Score file", { exact: true }).setInputFiles(guitarFile);
  const [accepted] = await Promise.all([
    page.waitForResponse(
      (reply) =>
        new URL(reply.url()).pathname === "/session/import" && reply.request().postDataJSON().call === "importAccept",
    ),
    button(window, "Open imported score").click(),
  ]);
  const { receipt } = await answer<ImportAccepted>(accepted);
  await expect.poll(() => current(window)).toBe(receipt.session);
  return receipt.session;
}

test("an unanswered Cut blocks the chooser and file input until the exact recovery and Undo", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const sourceID = await current(window);
    if (!sourceID) throw new Error("Missing the source tab.");
    await button(window, "New score").click();
    await window.settle();
    const otherID = await current(window);
    if (!otherID) throw new Error("Missing the other tab.");
    await activate(window, sourceID);
    await page.getByRole("application", { name: "Score", exact: true }).focus();
    const before = await writeImportPassage(window);
    const submitted: { intent: Intent; page: PageRequest }[] = [];
    const traffic: string[] = [];
    const choosers: object[] = [];
    page.on("filechooser", (chooser) => choosers.push(chooser));
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session/import") traffic.push(request.postDataJSON().call);
    });
    await page.route("**/session", async (route) => {
      const request = route.request();
      if (!sessionCall(request, "submit")) return route.continue();
      const body = request.postDataJSON();
      if (body.intent.action.do !== "beats") return route.continue();
      submitted.push(body);
      if (submitted.length === 1) await route.fulfill({ json: { ok: null } });
      else await route.continue();
    });
    await window.press(command(window, "x"));
    expect(await page.locator(".bar-notice").innerText()).toContain("Press Enter");
    expect(submitted).toHaveLength(1);
    await tab(window, otherID).click();
    expect(await current(window)).toBe(sourceID);

    const review = page.getByRole("region", { name: "Review score import" });
    const notice = review.getByRole("alert");
    const admission = Promise.race([
      page.waitForEvent("filechooser").then(() => "chooser"),
      notice.waitFor().then(() => "refusal"),
    ]);
    await button(window, "Import score…").click();
    expect(await admission).toBe("refusal");
    expect(await notice.innerText()).toMatch(/current input before importing a score/i);
    expect(choosers).toHaveLength(0);
    expect(traffic).toEqual([]);
    await page.getByLabel("Score file", { exact: true }).setInputFiles(guitarFile);
    await window.settle();
    expect(await notice.innerText()).toMatch(/current input before importing a score/i);
    expect(choosers).toHaveLength(0);
    expect(traffic).toEqual([]);
    expect(await current(window)).toBe(sourceID);
    expect(await tabs(window).getByRole("tab").count()).toBe(2);
    expect(await frets(window)).toEqual(["3", "5"]);
    expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.2");

    await review.getByRole("button", { name: "Close", exact: true }).click();
    expect(await window.hasFocus()).toBe(true);
    const cut = await window.change("Enter");
    const [original, retry] = submitted;
    expect(submitted).toHaveLength(2);
    expect(retry).toEqual(original);
    expect(cut.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(cut.page.score.revision).toBe(nextRevision(before));
    await expect.poll(() => frets(window)).toEqual([]);
    const undone = await window.change(window.shortcuts.undo);
    expect(undone.reply).toMatchObject({ result: "done", change: { kind: "undone" } });
    expect(undone.page.score.parts).toEqual(before.score.parts);
    const imported = await importGuitar(window);
    expect(imported).not.toBe(sourceID);
    expect(await tabs(window).getByRole("tab").count()).toBe(3);
    expect(traffic.filter((call) => call === "importStart" || call === "importAccept")).toEqual([
      "importStart",
      "importAccept",
    ]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("an idle selected rest can import in another tab while a checked Copy reply stays parked", async () => {
  const window = await desk.open();
  const { page } = window;
  let release = () => {};
  const pending = new Promise<void>((ready) => {
    release = ready;
  });
  const drawnRests = () =>
    page.locator(".drawing text").evaluateAll((texts) => texts.filter((text) => text.textContent === "\uE4E5").length);
  try {
    const source = await writeImportPassage(window);
    await button(window, "New score").click();
    await window.settle();
    await page.getByRole("application", { name: "Score", exact: true }).focus();
    const firstRest = await window.change("r");
    await expect.poll(drawnRests).toBeGreaterThan(0);
    const oneRest = await drawnRests();
    const drawing = await page.locator(".drawing > div").elementHandle();
    if (!drawing) throw new Error("Missing the drawn first rest.");
    await window.press("ArrowRight");
    const other = (await window.change("r")).page;
    expect(other.score.revision).toBe(nextRevision(firstRest.page));
    expect(other.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells.slice(0, 2)).toMatchObject([
      { onset: "0", kind: "rest" },
      { onset: "1", kind: "rest" },
    ]);
    await expect.poll(() => drawing.evaluate((node) => node.isConnected)).toBe(false);
    await expect.poll(drawnRests).toBeGreaterThan(oneRest);
    await window.press("ArrowLeft");
    await window.press("Shift+ArrowRight");
    expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.2");
    await page.locator('.beat-selection[data-view="tab"]').waitFor();
    const otherID = other.score.session;
    await activate(window, source.score.session);
    await page.getByRole("application", { name: "Score", exact: true }).focus();
    await expect.poll(() => frets(window)).toEqual(["3", "5"]);
    await page.locator('.beat-selection[data-view="tab"]').waitFor();
    expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.2");
    let held: Submitted | undefined;
    const starts: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session/import") return;
      const body = request.postDataJSON();
      if (body.call === "importStart") starts.push(body.session);
    });
    await page.route("**/session", async (route) => {
      const request = route.request();
      if (request.postDataJSON()?.intent?.action?.passage?.command !== "copy") return route.continue();
      const response = await route.fetch();
      held = await answer<Submitted>(response);
      await pending;
      await route.fulfill({ response });
    });
    await page.keyboard.press(command(window, "c"));
    await expect.poll(() => held?.beatClipboard?.count).toBe(2);
    expect(held?.reply).toMatchObject({ result: "done", change: { kind: "unchanged" } });
    await tab(window, otherID).click();
    await expect.poll(() => current(window)).toBe(otherID);
    await expect.poll(drawnRests).toBeGreaterThan(oneRest);
    await page.locator('.beat-selection[data-view="tab"]').waitFor();
    expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.2");
    const imported = await importGuitar(window);
    expect(starts).toEqual([otherID]);
    expect(imported).not.toBe(otherID);
    expect(await tabs(window).getByRole("tab").count()).toBe(3);

    const received = page.waitForResponse(
      (response) =>
        sessionCall(response.request(), "submit") &&
        response.request().postDataJSON().intent.action.passage?.command === "copy",
    );
    release();
    await received;
    await window.settle();
    expect(await current(window)).toBe(imported);
    await activate(window, source.score.session);
    expect(await page.locator(".bar-notice").innerText()).toBe("Copied 2 beats.");
    expect(await frets(window)).toEqual(["3", "5"]);
    expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.2");
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await page.close();
  }
});

test("repeatedly pastes into a different session after closing the source, then saves and reopens the target", async () => {
  const window = await desk.open();
  try {
    const source = (await window.change("5")).page;
    const sourceID = source.score.session;
    const copied = await beat(window, () => window.press(command(window, "c")));
    const clipboard = `${sourceID}:${copied.intent.operation}`;
    expect(copied.beatClipboard).toEqual({ token: clipboard, count: 1 });
    expect(copied.page.score.revision).toBe(source.score.revision);
    expect(copied.reply).toMatchObject({ result: "done", change: { kind: "unchanged" } });

    await button(window, "New score").click();
    await window.settle();
    const target = (await window.change("7")).page;
    const targetID = target.score.session;
    expect(targetID).not.toBe(sourceID);
    expect(target.score.revision).toBe(source.score.revision);
    const id = await save(window);

    await activate(window, sourceID);
    await window.press(command(window, "w"));
    const close = window.page.getByRole("dialog", { name: "Close Guitar?", exact: true });
    const closing = await responseFor(
      window,
      "project",
      () => close.getByRole("button", { name: "Discard and Close", exact: true }).click(),
      "closeProject",
    );
    expect(await answer<ProjectResult>(closing)).toEqual({ kind: "closed", session: sourceID });
    expect(await tab(window, sourceID).count()).toBe(0);
    expect(await current(window)).toBe(targetID);
    expect(await frets(window)).toEqual(["7"]);

    const paste = () => window.press(command(window, "v"));
    await window.press("ArrowRight");
    const first = await beat(window, paste);
    expect(first.intent).toMatchObject({
      session: targetID,
      expected: target.score.revision,
      action: { do: "beats", passage: { command: "paste", clipboard, replace: false, at: { onset: "1" } } },
    });
    expect(first.reply).toMatchObject({ result: "done", revision: nextRevision(target), change: { kind: "edited" } });
    expect(first.page.project).toEqual({ id, dirty: true });
    expect(await frets(window)).toEqual(["7", "5"]);

    await window.press("ArrowRight");
    const second = await beat(window, paste);
    expect(second.intent).toMatchObject({
      session: targetID,
      expected: first.page.score.revision,
      action: { do: "beats", passage: { command: "paste", clipboard, replace: false, at: { onset: "2" } } },
    });
    expect(second.reply).toMatchObject({
      result: "done",
      revision: nextRevision(first.page),
      change: { kind: "edited" },
    });
    expect(await frets(window)).toEqual(["7", "5", "5"]);

    const undone = await window.change(window.shortcuts.undo);
    expect(undone.page.score.session).toBe(targetID);
    expect(undone.reply).toMatchObject({
      result: "done",
      revision: nextRevision(second.page),
      change: { kind: "undone" },
    });
    expect(undone.page.score.parts).toEqual(first.page.score.parts);
    expect(await frets(window)).toEqual(["7", "5"]);

    expect(await save(window)).toBe(id);
    await button(window, "New score").click();
    await window.settle();
    await activate(window, targetID);
    await window.press(command(window, "w"));
    await tab(window, targetID).waitFor({ state: "detached" });
    await openLibrary(window);
    const opened = await responseFor(window, "project", () => button(window, `Open Project ${id}`).click(), "open");
    const reopened = await answer<ProjectResult>(opened);
    if (reopened.kind !== "opened") throw new Error("Missing reopened project.");
    expect(reopened.page.score.session).not.toBe(targetID);
    expect(reopened.page.project).toEqual({ id, dirty: false });
    expect(reopened.page.canUndo).toBe(false);
    expect(await frets(window)).toEqual(["7", "5"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("incompatible destination staves refuse the same clipboard without editing or losing it", async () => {
  const window = await desk.open();
  try {
    const source = (await window.change("5")).page;
    const copied = await beat(window, () => window.press(command(window, "c")));
    const clipboard = `${source.score.session}:${copied.intent.operation}`;

    const [opened] = await Promise.all([
      window.page.waitForResponse((response) => sessionCall(response.request(), "open")),
      window.choose("electricGuitar7"),
    ]);
    const target = await answer<Page>(opened);
    expect(target.score.session).not.toBe(source.score.session);
    const instrument = target.score.parts[0]?.instrument;
    if (instrument?.kind !== "fretted") throw new Error("Missing seven-string guitar.");
    expect(instrument.strings).toHaveLength(7);
    const refused = await beat(window, () => window.press(command(window, "v")));
    expect(refused.intent).toMatchObject({ session: target.score.session, action: { passage: { clipboard } } });
    expect(refused.reply).toMatchObject({ result: "refused" });
    expect(refused.page.score).toEqual(target.score);
    expect(refused.page.canUndo).toBe(false);
    expect(await window.page.getByRole("dialog", { name: "Replace selected beats?", exact: true }).count()).toBe(0);
    expect(await frets(window)).toEqual([]);

    await activate(window, source.score.session);
    await window.press("ArrowRight");
    const accepted = await beat(window, () => window.press(command(window, "v")));
    expect(accepted.intent).toMatchObject({ session: source.score.session, action: { passage: { clipboard } } });
    expect(accepted.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(await frets(window)).toEqual(["5", "5"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("a replacement decision cannot overwrite a target advanced by another writer", async () => {
  const window = await desk.open();
  try {
    await window.press("5");
    const copied = await beat(window, () => window.press(command(window, "c")));
    await window.press("ArrowRight");
    const before = (await window.change("7")).page;
    const preview = await beat(window, () => window.press(command(window, "v")));
    expect(preview.reply).toMatchObject({ result: "refused", refusal: { reason: "beatReplacementRequired" } });
    const dialog = window.page.getByRole("dialog", { name: "Replace selected beats?", exact: true });
    await dialog.waitFor();

    const cell = before.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells.find(({ onset }) => onset === "1");
    if (cell?.kind !== "notes" || !cell.notes[0]) throw new Error("Missing destination tone.");
    const request = preview.response.request();
    const client = (await request.allHeaders())["x-client"];
    if (!client) throw new Error("Missing mounted session client.");
    const headers = { "x-client": client };
    const page = request.postDataJSON().page as PageRequest;
    const external: Intent = {
      session: before.score.session,
      expected: before.score.revision,
      operation: randomUUID().replaceAll("-", ""),
      action: { do: "edit", edits: [{ do: "changeFret", note: cell.notes[0].note, stop: { string: 1, fret: 9 } }] },
    };
    const advance = await window.page.request.post(preview.response.url(), {
      headers,
      data: { call: "submit", intent: external, page },
    });
    const advanced = await answer<Submitted>(advance);
    expect(advanced.reply).toMatchObject({
      result: "done",
      revision: nextRevision(before),
      change: { kind: "edited" },
    });

    const attempted = await beat(window, () =>
      dialog.getByRole("button", { name: "Replace contents", exact: true }).click(),
    );
    expect(attempted.intent.expected).toBe(before.score.revision);
    expect(attempted.intent.action).toEqual({
      ...preview.intent.action,
      passage: { ...preview.intent.action.passage, clipboard: copied.beatClipboard?.token, replace: true },
    });
    expect(attempted.reply).toEqual({ result: "stale", current: advanced.page.score.revision });
    expect(attempted.page.score).toEqual(advanced.page.score);
    expect(await dialog.count()).toBe(0);
    expect(await frets(window)).toEqual(["5", "9"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("a delayed copy cannot use an earlier token and does not replace the target's whole-bar clipboard", async () => {
  const window = await desk.open();
  let release = () => {};
  const pending = new Promise<void>((resolve) => {
    release = resolve;
  });
  try {
    await window.press("3", "ArrowRight");
    const source = (await window.change("5")).page;
    const early = await beat(window, () => window.press(command(window, "c")));
    expect(early.beatClipboard?.count).toBe(1);

    await button(window, "New score").click();
    await window.settle();
    const target = (await window.change("8")).page;
    const whole = await window.change(window.shortcuts.copyBars);
    expect(whole.page.clipboard?.count).toBe(1);
    await activate(window, source.score.session);
    await window.press("ArrowLeft");
    let held: Submitted | undefined;
    let operation: string | undefined;
    const submits: Request[] = [];
    window.page.on("request", (request) => {
      if (sessionCall(request, "submit")) submits.push(request);
    });
    await window.page.route("**/session", async (route) => {
      const request = route.request();
      const action = request.postDataJSON()?.intent?.action;
      if (held || action?.do !== "beats" || action.passage?.command !== "copy") return route.continue();
      const response = await route.fetch();
      operation = request.postDataJSON().intent.operation;
      held = await answer<Submitted>(response);
      await pending;
      await route.fulfill({ response });
    });
    const copyResponse = window.page.waitForResponse((response) => sessionCall(response.request(), "submit"));
    await window.page.keyboard.press(command(window, "c"));
    await expect.poll(() => held?.reply).toMatchObject({ result: "done", change: { kind: "unchanged" } });
    expect(submits[0]?.postDataJSON().intent.action.passage.previous).toBe(early.beatClipboard?.token);

    // Keep the delayed response in flight while switching. Settling the entire window
    // would wait on the response that this test is deliberately holding back.
    await tab(window, target.score.session).click();
    await expect.poll(() => current(window)).toBe(target.score.session);
    await window.page.getByRole("application", { name: "Score", exact: true }).focus();
    await window.page.keyboard.press("ArrowRight");
    await expect.poll(() => window.text()).toMatch(/^Bar 1, beat 2,/);
    await window.page.keyboard.press(command(window, "v"));
    await window.page.evaluate(() => new Promise(requestAnimationFrame));
    expect(submits).toHaveLength(1);
    expect(await frets(window)).toEqual(["8"]);

    release();
    await copyResponse;
    await window.settle();
    const paste = await beat(window, () => window.press(command(window, "v")));
    expect(paste.intent).toMatchObject({
      session: target.score.session,
      action: { passage: { clipboard: `${source.score.session}:${operation}`, command: "paste", replace: false } },
    });
    expect(paste.page.clipboard).toEqual(whole.page.clipboard);
    expect(await frets(window)).toEqual(["8", "3"]);

    await button(window, "Select bar 2").click();
    await window.settle();
    const barPaste = await responseFor(window, "submit", () => window.press(window.shortcuts.pasteBars));
    expect(barPaste.request().postDataJSON().intent.action).toMatchObject({
      do: "bars",
      command: "paste",
      clipboard: whole.page.clipboard?.token,
    });
    expect(await frets(window)).toEqual(["8", "3", "8"]);

    await activate(window, source.score.session);
    const barCopy = await window.change(window.shortcuts.copyBars);
    expect(barCopy.page.clipboard?.token).not.toBe(whole.page.clipboard?.token);
    await activate(window, target.score.session);
    await window.press("Escape");
    await window.goTo(3);
    const menuPaste = window.page.getByRole("menuitem", { name: "Paste", exact: true });
    const before = window.page.getByRole("menuitem", { name: "Paste before", exact: true });
    await button(window, "Edit").click();
    expect(await menuPaste.isDisabled()).toBe(true);
    expect(await before.isDisabled()).toBe(true);
    await window.press("Escape");
    await window.page.getByRole("application", { name: "Score", exact: true }).focus();
    const count = submits.length;
    await window.press(command(window, "v"));
    expect(submits).toHaveLength(count);
    expect(await frets(window)).toEqual(["8", "3", "8"]);
    await button(window, "Select bar 3").click();
    await window.settle();
    await button(window, "Edit").click();
    expect(await menuPaste.isEnabled()).toBe(true);
    expect(await before.isEnabled()).toBe(true);
    await window.press("Escape");
    expect(submits).toHaveLength(count);
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await window.page.close();
  }
});
