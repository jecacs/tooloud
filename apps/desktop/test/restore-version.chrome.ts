import { randomUUID } from "node:crypto";
import { mkdtemp, rename, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Request, Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type {
  Page,
  ProjectResult,
  RestoreVersionResult,
  SavedVersionList,
  Submitted,
} from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-restore-version-"));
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

const frets = async (window: Window) => (await window.frets()).map(({ text }) => text);
const score = (window: Window) => window.page.getByRole("application", { name: "Score", exact: true });
const before = (window: Window) => window.page.getByRole("combobox", { name: "Before", exact: true });
const chooseRestore = (window: Window, number = 1) => button(window, `Restore Save ${number}…`);
const dialog = (window: Window, number = 1) => window.page.getByRole("dialog", { name: `Restore Save ${number}?` });
const checkRestore = (window: Window) => button(window, "Check Restore result");
const libraryButton = (window: Window) => button(window, /^Project library,/u);
const command = (window: Window, key: string) => `${window.shortcuts.undo.split("+")[0]}+${key}`;
const newOperation = () => randomUUID().replaceAll("-", "");
const focused = (locator: ReturnType<typeof button>) =>
  locator.evaluate((element) => element === document.activeElement);

function matches(request: Request, action: string, call = "project"): boolean {
  if (new URL(request.url()).pathname !== "/session") return false;
  const body = request.postDataJSON();
  return body?.call === call && (action === "" || body.action === action);
}

async function answer<T>(response: Pick<Response, "json">): Promise<T> {
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  return result.ok;
}

async function send(window: Window, action: string, run: () => Promise<unknown>, call = "project") {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => matches(response.request(), action, call)),
    run(),
  ]);
  return response;
}

function watch(window: Window, call = "project") {
  const requests: Request[] = [];
  window.page.on("request", (request) => {
    if (matches(request, "", call)) requests.push(request);
  });
  return requests;
}

function barrier() {
  let release = () => {};
  const wait = new Promise<void>((resume) => {
    release = resume;
  });
  return { wait, release };
}

async function capture(window: Window, name: string) {
  const directory = process.env.TOO_LOUD_RESTORE_CAPTURES;
  if (directory) await window.page.screenshot({ path: join(directory, `restore-${name}.png`) });
}

async function restoreLayout(window: Window) {
  return window.page.evaluate(() => {
    const rect = (element: Element) => {
      const { left, right, top, bottom, width, height } = element.getBoundingClientRect();
      return { left, right, top, bottom, width, height };
    };
    const clips = (overflow: string) => /^(auto|scroll|hidden|clip)$/u.test(overflow);
    const measure = (element: Element) => {
      const box = rect(element);
      let left = Math.max(0, box.left);
      let right = Math.min(innerWidth, box.right);
      let top = Math.max(0, box.top);
      let bottom = Math.min(innerHeight, box.bottom);
      for (let ancestor = element.parentElement; ancestor; ancestor = ancestor.parentElement) {
        const { overflowX, overflowY } = getComputedStyle(ancestor);
        const area = rect(ancestor);
        if (clips(overflowX)) {
          left = Math.max(left, area.left + ancestor.clientLeft);
          right = Math.min(right, area.left + ancestor.clientLeft + ancestor.clientWidth);
        }
        if (clips(overflowY)) {
          top = Math.max(top, area.top + ancestor.clientTop);
          bottom = Math.min(bottom, area.top + ancestor.clientTop + ancestor.clientHeight);
        }
      }
      const hit = document.elementFromPoint((box.left + box.right) / 2, (box.top + box.bottom) / 2);
      return {
        ...box,
        visibleWidth: Math.max(0, right - left),
        fullyVisible: right - left >= box.width - 1 && bottom - top >= box.height - 1,
        hittable: !!hit && element.contains(hit),
      };
    };
    const control = (selector: string) => {
      const element = document.querySelector(selector);
      if (!element) throw new Error(`Missing Restore control ${selector}.`);
      return measure(element);
    };
    const strip = document.querySelector(".document-strip");
    const warning = strip?.querySelector(".song-feedback");
    const projects = strip?.querySelector(".projects");
    if (!strip || !projects) throw new Error("Missing project controls.");
    const tabs = [...document.querySelectorAll(".document-tab-list [role=tab]")].map((tab) => ({
      ...measure(tab),
      session: tab.getAttribute("data-document"),
      selected: tab.getAttribute("aria-selected") === "true",
    }));
    const tabBar = control(".document-tabs");
    const example = control('select[aria-label="Open a score"]');
    const plus = control('button[aria-label="New score"]');
    const check = strip.querySelector(".restore-check");
    const project = control(".project-toggle");
    const message = warning && {
      ...measure(warning),
      requiredHeight: warning.scrollHeight,
      visibleHeight: warning.clientHeight,
      text: warning.textContent,
      role: warning.getAttribute("role"),
    };
    const separate = (a: ReturnType<typeof rect>, b: ReturnType<typeof rect>) =>
      a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top;
    return {
      viewport: { width: innerWidth, height: innerHeight },
      tabs,
      tabBar,
      example,
      plus,
      check: check && measure(check),
      project,
      message,
      wrap: getComputedStyle(strip).flexWrap,
      restoreState: projects.getAttribute("data-restore-state"),
      tabsClearOfExamples: tabs.every((tab) => separate(tab, example)) && separate(plus, example),
      warningVisible: Boolean(message?.fullyVisible && message.requiredHeight <= message.visibleHeight + 1),
      noHorizontalOverflow:
        strip.scrollWidth <= strip.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth + 1,
    };
  });
}

type TabLayout = Awaited<ReturnType<typeof restoreLayout>>;

function expectAlertLayout(layout: TabLayout, error: string) {
  expect(layout.viewport).toEqual({ width: 720, height: 480 });
  expect(layout.tabs).toHaveLength(2);
  for (const tab of layout.tabs) {
    expect(tab.visibleWidth, JSON.stringify(layout)).toBeGreaterThanOrEqual(60);
    expect(tab.hittable).toBe(true);
  }
  expect(layout.restoreState).toBeNull();
  expect(layout.tabsClearOfExamples).toBe(true);
  expect(layout.noHorizontalOverflow).toBe(true);
  expect(layout.warningVisible).toBe(true);
  expect(layout.message).toMatchObject({ role: "alert", text: error });
}

async function clickTabCenter(window: Window, session: string, layout: TabLayout) {
  const tab = layout.tabs.find((item) => item.session === session);
  if (!tab) throw new Error("Missing the addressed tab.");
  expect(tab.hittable).toBe(true);
  await window.page.mouse.click((tab.left + tab.right) / 2, (tab.top + tab.bottom) / 2);
  const target = window.page.locator(`[role=tab][data-document="${session}"]`);
  await expect.poll(() => target.getAttribute("aria-selected")).toBe("true");
  await window.settle();
}

function projectWrites(requests: readonly Request[]) {
  return requests.filter((request) =>
    ["save", "restoreVersion", "closeProject", "leaveUncertain"].some((action) => matches(request, action)),
  );
}

async function showLibrary(window: Window) {
  if ((await libraryButton(window).getAttribute("aria-expanded")) !== "true") await libraryButton(window).click();
}

async function save(window: Window) {
  const receipt = await answer<ProjectResult>(await send(window, "save", () => button(window, "Save project").click()));
  if (receipt.kind !== "saved") throw new Error("Missing Save receipt.");
  await window.settle();
  return receipt;
}

async function refret(window: Window, from: string, to: string) {
  await window.click((await window.frets()).find(({ text }) => text === from));
  return (await window.change(to, "Enter")).page;
}

async function twoSaves(window: Window) {
  await window.change("0", "Enter");
  const first = await save(window);
  const secondEdit = await refret(window, "0", "2");
  const second = await save(window);
  expect(second.project.id).toBe(first.project.id);
  return { first, second, secondEdit };
}

async function listVersions(window: Window) {
  await showLibrary(window);
  const response = await send(window, "listVersions", () => button(window, "Saved versions").click());
  await before(window).waitFor();
  return answer<SavedVersionList>(response);
}

async function openRestore(window: Window, id: string, number = 1) {
  await listVersions(window);
  await before(window).selectOption(id);
  await chooseRestore(window, number).click();
  await dialog(window, number).waitFor();
}

async function finishRestore(window: Window, number = 1, check = false) {
  const action = check
    ? checkRestore(window)
    : dialog(window, number).getByRole("button", { name: "Restore Save", exact: true });
  const result = await answer<RestoreVersionResult>(await send(window, "restoreVersion", () => action.click()));
  await window.settle();
  return result;
}

const firstCell = (page: Page) => page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];

test("a fresh reopen can Restore Save 1 as one edit, Undo to unsaved work, Redo and explicitly Save 3", async () => {
  let window = await desk.open({ width: 1280, height: 800 });
  try {
    const { first, second, secondEdit } = await twoSaves(window);
    await showLibrary(window);
    await send(window, "closeProject", () => button(window, "Close project…").click());
    await window.settle();
    await window.page.close();
    window = await desk.open({ width: 1280, height: 800 });
    await showLibrary(window);
    const opened = await answer<Extract<ProjectResult, { kind: "opened" }>>(
      await send(window, "open", () => button(window, `Open Project ${first.project.id}`).click()),
    );
    expect(opened.page).toMatchObject({ score: { revision: "2" }, canUndo: false, canRedo: false });
    expect(opened.page.score.session).not.toBe(secondEdit.score.session);
    await window.settle();
    const dirty = await refret(window, "2", "5");
    const note = firstCell(dirty);
    if (note?.kind !== "notes") throw new Error("Missing written note.");
    const noteId = note.notes[0]?.note;
    const projectRequests = watch(window);
    const submits = watch(window, "submit");

    const listed = await listVersions(window);
    expect(listed).toMatchObject({ head: second.version, versions: [first.version, second.version] });
    expect(await chooseRestore(window).count()).toBe(0);
    await before(window).selectOption(first.version);
    await chooseRestore(window).click();
    const cancel = dialog(window).getByRole("button", { name: "Cancel", exact: true });
    const text = await dialog(window).innerText();
    expect(text).toContain(`Project ${first.project.id}`);
    expect(text).toContain("Your unsaved edits will be replaced.");
    expect(text).toContain("All saved versions are kept.");
    expect(text).toContain("Undo");
    expect(await focused(cancel)).toBe(true);
    await capture(window, "wide-dirty-confirmation");
    const beforeCancel = projectRequests.length;
    await cancel.click();
    await dialog(window).waitFor({ state: "hidden" });
    expect(await focused(chooseRestore(window))).toBe(true);
    await chooseRestore(window).click();
    await window.page.keyboard.press("Escape");
    await dialog(window).waitFor({ state: "hidden" });
    expect(await focused(chooseRestore(window))).toBe(true);
    expect(projectRequests).toHaveLength(beforeCancel);
    expect(submits).toHaveLength(0);
    expect(await frets(window)).toEqual(["5"]);

    await chooseRestore(window).click();
    const confirmed = dialog(window).getByRole("button", { name: "Restore Save", exact: true });
    const response = await send(window, "restoreVersion", () =>
      confirmed.evaluate((node: HTMLButtonElement) => {
        node.click();
        node.click();
      }),
    );
    const call = response.request().postDataJSON();
    const result = await answer<RestoreVersionResult>(response);
    await window.settle();
    expect(call).toEqual({
      call: "project",
      action: "restoreVersion",
      session: dirty.score.session,
      id: first.project.id,
      revision: dirty.score.revision,
      operation: expect.stringMatching(/^[0-9a-f]{32}$/u),
      source: first.version,
      head: second.version,
      page: {
        first: 1,
        count: 16,
        voice: dirty.voice,
        staff: dirty.staff,
        step: { base: "quarter", dots: 0, tuplet: null },
        caret: { measure: dirty.score.measures[0]?.measure, onset: "0" },
      },
    });
    expect(result).toMatchObject({
      kind: "restored",
      head: second.version,
      reply: { result: "done", revision: "4", change: { kind: "edited", notes: [], events: [] } },
      page: { score: { session: dirty.score.session, revision: "4" }, project: { id: first.project.id, dirty: true } },
    });
    expect(firstCell(result.page)).toMatchObject({ notes: [{ note: noteId, midi: 64, stop: { string: 1, fret: 0 } }] });
    expect(await frets(window)).toEqual(["0"]);
    await capture(window, "wide-restored");
    expect(projectRequests.filter((request) => matches(request, "restoreVersion"))).toHaveLength(1);
    expect(projectRequests.filter((request) => matches(request, "save"))).toHaveLength(0);

    await score(window).focus();
    const undone = await window.change(window.shortcuts.undo);
    expect(firstCell(undone.page)).toMatchObject({ notes: [{ note: noteId, stop: { string: 1, fret: 5 } }] });
    expect(undone.page).toMatchObject({ canRedo: true, project: { dirty: true } });
    expect(await checkRestore(window).count()).toBe(0);
    const redone = await window.change(window.shortcuts.redo);
    expect(firstCell(redone.page)).toMatchObject({ notes: [{ note: noteId, stop: { string: 1, fret: 0 } }] });
    const third = await save(window);
    expect(third.version).not.toBe(first.version);
    expect(third.version).not.toBe(second.version);
    await showLibrary(window);
    await send(window, "closeProject", () => button(window, "Close project…").click());
    await window.settle();
    await window.page.close();
    window = await desk.open();
    await showLibrary(window);
    const reopened = await answer<Extract<ProjectResult, { kind: "opened" }>>(
      await send(window, "open", () => button(window, `Open Project ${first.project.id}`).click()),
    );
    expect(firstCell(reopened.page)).toMatchObject({ notes: [{ stop: { string: 1, fret: 0 }, midi: 64 }] });
    expect(reopened.page).toMatchObject({ canUndo: false, canRedo: false, project: { dirty: false } });
    expect(await listVersions(window)).toMatchObject({
      head: third.version,
      versions: [first.version, second.version, third.version],
    });
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("explicitly restoring the latest identical Save preserves placement and Redo", async () => {
  const window = await desk.open();
  try {
    const original = (await window.change("0", "Enter")).page;
    const note = notesAtStart(original)[0]?.note;
    if (!note) throw new Error("Missing the first saved note.");
    const expectNotice = async (text: string) => {
      const status = window.page.getByRole("status").and(window.page.getByText(text, { exact: true }));
      await expect.poll(() => status.count(), { message: text }).toBe(1);
      expect(await status.isVisible()).toBe(true);
    };
    const first = await save(window);
    const second = await save(window);
    expect(second.version).not.toBe(first.version);
    await refret(window, "0", "5");
    await score(window).focus();
    const undone = await window.change(window.shortcuts.undo);
    await window.click((await window.frets())[0]);
    const placement = await window.text();
    await openRestore(window, second.version, 2);
    const unchanged = await finishRestore(window, 2);
    expect(unchanged).toMatchObject({
      source: second.version,
      head: second.version,
      reply: { revision: undone.page.score.revision, change: { kind: "unchanged" } },
      page: { canRedo: true },
    });
    expect(await window.text()).toBe(placement);
    expect(await button(window, "Redo").isEnabled()).toBe(true);
    await expectNotice("The working score already matched Save 2.");
    await score(window).focus();
    const redone = await window.change(window.shortcuts.redo);
    expect(redone.reply).toMatchObject({ result: "done", change: { kind: "redone" } });
    expect(firstCell(redone.page)).toMatchObject({
      notes: [{ note, stop: { string: 1, fret: 5 } }],
    });
    await expect.poll(() => frets(window)).toEqual(["5"]);
    expect(await checkRestore(window).count()).toBe(0);
    await expectNotice("The working score already matched Save 2.");
  } finally {
    await window.page.close();
  }
});

test("a compact timed-out Restore stays fenced and an exact check beats the late reply", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const held = barrier();
  const committed = barrier();
  try {
    const { first } = await twoSaves(window);
    const dirty = await refret(window, "2", "5");
    const scratch = await answer<Page>(await send(window, "", () => button(window, "New score").click(), "open"));
    await window.settle();
    await window.change("7");
    await window.page.locator(`[role=tab][data-document="${dirty.score.session}"]`).click();
    await window.settle();
    const writes = watch(window);
    const opens = watch(window, "open");
    const calls: unknown[] = [];
    await window.page.route("**/session", async (route) => {
      if (!matches(route.request(), "restoreVersion")) return route.continue();
      calls.push(route.request().postDataJSON());
      if (calls.length > 1) return route.continue();
      const response = await route.fetch();
      expect((await answer<RestoreVersionResult>(response)).reply.change.kind).toBe("edited");
      committed.release();
      await held.wait;
      await route.fulfill({ response });
    });
    await openRestore(window, first.version);
    await capture(window, "compact-dirty-confirmation");
    await window.page.clock.install();
    await dialog(window).getByRole("button", { name: "Restore Save", exact: true }).click();
    await committed.wait;
    await window.page.clock.fastForward(5000);
    await expect.poll(() => checkRestore(window).isEnabled()).toBe(true);
    const measurements = [];
    for (const width of [720, 880, 881, 960, 1280]) {
      const height = width === 1280 ? 800 : 480;
      await window.page.setViewportSize({ width, height });
      const dimensions = { viewport: { width, height } };
      await expect.poll(() => restoreLayout(window)).toMatchObject(dimensions);
      measurements.push(await restoreLayout(window));
    }
    await window.page.setViewportSize({ width: 720, height: 480 });
    await capture(window, "compact-unknown");
    const captures = process.env.TOO_LOUD_RESTORE_CAPTURES;
    if (captures) await writeFile(join(captures, "restore-unknown-layout.json"), JSON.stringify(measurements, null, 2));
    const blockedAt = writes.length;
    await window.page.evaluate(() => globalThis.dispatchEvent(new Event("tooloud-close-request")));
    await window.page.keyboard.press(command(window, "s"));
    await window.page.keyboard.press(command(window, "n"));
    expect(
      writes.slice(blockedAt).every((request) => !matches(request, "save") && !matches(request, "closeProject")),
    ).toBe(true);
    expect(opens).toHaveLength(0);
    expect(
      await window.page.locator(`[role=tab][data-document="${scratch.score.session}"]`).getAttribute("aria-selected"),
    ).toBe("false");
    expect(await button(window, "Import score…").isDisabled()).toBe(true);
    expect(await frets(window)).toEqual(["5"]);

    const resultPromise = send(window, "restoreVersion", () => checkRestore(window).click());
    const result = await answer<RestoreVersionResult>(await resultPromise);
    expect(result).toMatchObject({
      reply: { revision: "4", change: { kind: "edited" } },
      page: { score: { session: dirty.score.session } },
    });
    await expect.poll(() => frets(window)).toEqual(["0"]);
    await capture(window, "compact-restored");
    expect(await window.page.getByText(/^The Restore result is unknown/u).count()).toBe(0);
    expect(await window.page.getByText("Save 1 restored.", { exact: true }).count()).toBe(1);
    const settledLayout = await restoreLayout(window);
    const documentFeedback = await window.page.locator("main .document-feedback").allTextContents();
    if (captures) {
      await writeFile(
        join(captures, "restore-compact-restored-state.json"),
        JSON.stringify({ ...settledLayout, documentFeedback }, null, 2),
      );
    }
    expect(documentFeedback).toEqual([]);
    expect(settledLayout.check).toBeNull();
    expect(settledLayout.warningVisible).toBe(true);
    expect(settledLayout.tabsClearOfExamples).toBe(true);
    expect(settledLayout.noHorizontalOverflow).toBe(true);
    expect(
      settledLayout.tabs.map(({ selected, hittable, fullyVisible }) => ({ selected, hittable, fullyVisible })),
    ).toEqual([
      { selected: true, hittable: true, fullyVisible: true },
      { selected: false, hittable: true, fullyVisible: true },
    ]);
    const tab = (id: string) => window.page.locator(`[role=tab][data-document="${id}"]`);
    await tab(scratch.score.session).click();
    await expect.poll(() => frets(window)).toEqual(["7"]);
    await tab(dirty.score.session).click();
    await expect.poll(() => frets(window)).toEqual(["0"]);
    expect(calls).toHaveLength(2);
    expect(calls[1]).toEqual(calls[0]);
    await score(window).focus();
    const undo = await answer<Submitted>(
      await send(window, "", () => window.page.keyboard.press(window.shortcuts.undo), "submit"),
    );
    expect(undo.page.canRedo).toBe(true);
    await expect.poll(() => frets(window)).toEqual(["5"]);
    const late = window.page.waitForResponse((response) => matches(response.request(), "restoreVersion"));
    held.release();
    await late;
    await window.settle();
    expect(await frets(window)).toEqual(["5"]);
    expect(await button(window, "Redo").isEnabled()).toBe(true);
    expect(await checkRestore(window).count()).toBe(0);
    for (const layout of measurements) {
      const evidence = JSON.stringify(layout);
      expect(layout.tabs).toHaveLength(2);
      expect(
        layout.tabs.every((tab) => tab.fullyVisible && tab.hittable),
        evidence,
      ).toBe(true);
      expect(layout.tabsClearOfExamples, evidence).toBe(true);
      expect(layout.plus.hittable).toBe(true);
      expect(layout.example.hittable).toBe(true);
      expect(layout.check?.hittable && layout.check.fullyVisible).toBe(true);
      expect(layout.project.hittable).toBe(true);
      expect(layout.warningVisible, evidence).toBe(true);
      expect(layout.noHorizontalOverflow, evidence).toBe(true);
    }
  } finally {
    held.release();
    await window.page.close();
  }
});

test("only a verified new saved head retires the stale Restore alert", async () => {
  const window = await desk.open();
  const refreshArrived = barrier();
  const deliverFresh = barrier();
  try {
    const { first, second } = await twoSaves(window);
    const dirty = await refret(window, "2", "5");
    const scratch = await answer<Page>(await send(window, "", () => button(window, "New score").click(), "open"));
    await window.settle();
    await window.change("7");
    await window.page.locator(`[role=tab][data-document="${dirty.score.session}"]`).click();
    await window.settle();
    await window.page.setViewportSize({ width: 720, height: 480 });
    const oldList = await listVersions(window);
    await before(window).selectOption(first.version);
    await chooseRestore(window).click();
    let newHead = "";
    let refreshes = 0;
    const warning = window.page.getByText("The latest Save changed. Refresh the list of Saves.");
    const outerError = "The project folder could not be listed.";
    await window.page.route("**/session", async (route) => {
      const request = route.request();
      if (matches(request, "restoreVersion") && !newHead) {
        const call = request.postDataJSON();
        const saved = await answer<Extract<ProjectResult, { kind: "saved" }>>(
          await route.fetch({
            postData: {
              call: "project",
              action: "save",
              operation: newOperation(),
              session: call.session,
              revision: call.revision,
            },
          }),
        );
        newHead = saved.version;
      } else if (matches(request, "list") && newHead) {
        return route.fulfill({ json: { error: { reason: "projectListFailed", message: outerError } } });
      } else if (matches(request, "listVersions") && newHead) {
        refreshes += 1;
        if (refreshes === 1) {
          return route.fulfill({ json: { error: { reason: "savedHistoryReadFailed", message: "Failed to read." } } });
        }
        if (refreshes === 2) return route.fulfill({ json: { ok: oldList } });
        if (refreshes === 3)
          return route.fulfill({ json: { ok: { ...oldList, session: "another-session", head: newHead } } });
        refreshArrived.release();
        await deliverFresh.wait;
      }
      await route.continue();
    });

    const response = await send(window, "restoreVersion", () =>
      dialog(window).getByRole("button", { name: "Restore Save" }).click(),
    );
    expect(await response.json()).toMatchObject({ error: { reason: "staleSavedHead" } });
    expect(response.request().postDataJSON()).toMatchObject({ revision: dirty.score.revision, head: second.version });
    await window.settle();
    expect(await checkRestore(window).count()).toBe(0);
    expect(await warning.count()).toBe(1);

    await libraryButton(window).click();
    await send(window, "list", () => libraryButton(window).click());
    expect(await warning.count()).toBe(1);
    expect(await window.page.getByText(outerError).count()).toBe(1);
    const layout = await restoreLayout(window);
    await capture(window, "compact-stale-head");
    const captures = process.env.TOO_LOUD_RESTORE_CAPTURES;
    if (captures) await writeFile(join(captures, "restore-compact-stale-layout.json"), JSON.stringify(layout, null, 2));
    expect(layout.viewport).toEqual({ width: 720, height: 480 });
    expect(
      layout.tabs.map(({ hittable, fullyVisible }) => [hittable, fullyVisible]),
      JSON.stringify(layout),
    ).toEqual([
      [true, true],
      [true, true],
    ]);
    expect(layout.tabsClearOfExamples).toBe(true);
    expect(layout.warningVisible).toBe(true);
    expect(layout.noHorizontalOverflow).toBe(true);
    await send(window, "listVersions", () => button(window, "Saved versions").click());
    expect(await warning.count()).toBe(1);
    expect(await button(window, "Refresh Saves").count()).toBe(1);
    await send(window, "listVersions", () => button(window, "Refresh Saves").click());
    expect(await before(window).inputValue()).toBe("");
    expect(await warning.count()).toBe(1);
    await button(window, "Close saved versions").click();
    await send(window, "listVersions", () => button(window, "Saved versions").click());
    expect(await button(window, "Refresh Saves").count()).toBe(1);
    expect(await warning.count()).toBe(1);

    const latest = send(window, "listVersions", () => button(window, "Refresh Saves").click());
    await refreshArrived.wait;
    expect(await warning.count()).toBe(1);
    deliverFresh.release();
    expect(await answer<SavedVersionList>(await latest)).toMatchObject({
      head: newHead,
      versions: [first.version, second.version, newHead],
    });
    await expect.poll(() => warning.count()).toBe(0);
    expect(await window.page.getByText(outerError, { exact: true }).count()).toBe(1);
    expect(await before(window).inputValue()).toBe("");
    expect(await chooseRestore(window).count()).toBe(0);
    const writes = watch(window);
    const submits = watch(window, "submit");
    const refreshed = await restoreLayout(window);
    await capture(window, "compact-fresh-head");
    if (captures)
      await writeFile(join(captures, "restore-compact-fresh-head.json"), JSON.stringify(refreshed, null, 2));
    expectAlertLayout(refreshed, outerError);
    await before(window).selectOption(newHead);
    expect(await chooseRestore(window, 3).isEnabled()).toBe(true);
    const selected = await restoreLayout(window);
    await capture(window, "compact-fresh-head-selected");
    if (captures)
      await writeFile(join(captures, "restore-compact-fresh-head-selected.json"), JSON.stringify(selected, null, 2));
    expectAlertLayout(selected, outerError);
    expect(await warning.count()).toBe(0);
    expect(await frets(window)).toEqual(["5"]);

    await clickTabCenter(window, scratch.score.session, selected);
    expect(await frets(window)).toEqual(["7"]);
    const other = await restoreLayout(window);
    expect(other.message).toBeNull();
    await clickTabCenter(window, dirty.score.session, other);
    expect(await frets(window)).toEqual(["5"]);
    expectAlertLayout(await restoreLayout(window), outerError);
    expect(projectWrites(writes)).toEqual([]);
    expect(submits).toEqual([]);
  } finally {
    deliverFresh.release();
    await window.page.close();
  }
});

test("transport and project alerts each leave both compact tabs reachable", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  try {
    const initial = await window.page
      .locator('[role="tab"][data-document][aria-selected="true"]')
      .getAttribute("data-document");
    if (!initial) throw new Error("Missing the first document.");
    const second = await answer<Page>(await send(window, "", () => button(window, "New score").click(), "open"));
    await window.settle();
    const clean = await restoreLayout(window);
    const selected = clean.tabs.find((tab) => tab.session === second.score.session && tab.selected);
    expect(clean.viewport).toEqual({ width: 720, height: 480 });
    expect(clean.tabs).toHaveLength(2);
    expect(clean.restoreState).toBeNull();
    expect(clean.message).toBeNull();
    expect(clean.wrap).toBe("nowrap");
    expect(clean.tabBar.top).toBe(clean.example.top);
    expect(clean.project.top).toBe(clean.example.top);
    expect(selected?.hittable).toBe(true);
    expect(selected?.visibleWidth).toBeGreaterThanOrEqual(60);

    const unrelated = "A generated preview failure.";
    await window.page.evaluate((message) => {
      Object.defineProperty(globalThis, "AudioContext", {
        configurable: true,
        value: class {
          constructor() {
            throw new Error(message);
          }
        },
      });
    }, unrelated);
    await button(window, "Play MIDI preview").click();
    await window.page.getByText(unrelated, { exact: true }).waitFor();
    const transport = await restoreLayout(window);
    const captures = process.env.TOO_LOUD_RESTORE_CAPTURES;
    if (captures)
      await writeFile(join(captures, "restore-compact-transport-error.json"), JSON.stringify(transport, null, 2));
    expectAlertLayout(transport, unrelated);
    await clickTabCenter(window, initial, transport);
    expect((await restoreLayout(window)).message).toBeNull();

    const outer = "The project folder could not be listed.";
    await window.page.route("**/session", async (route) => {
      if (!matches(route.request(), "list")) return route.continue();
      await route.fulfill({ json: { error: { reason: "projectListFailed", message: outer } } });
    });
    const listing = await send(window, "list", () => libraryButton(window).click());
    expect(await listing.json()).toMatchObject({ error: { reason: "projectListFailed" } });
    await window.page.getByText(outer, { exact: true }).waitFor();
    await window.settle();
    const refused = await restoreLayout(window);
    if (captures)
      await writeFile(
        join(captures, "restore-compact-project-list-error.json"),
        JSON.stringify({ clean, transport, refused }, null, 2),
      );
    await capture(window, "compact-project-list-error");
    expectAlertLayout(refused, outer);

    const writes = watch(window);
    const submits = watch(window, "submit");
    await clickTabCenter(window, second.score.session, refused);
    const away = await restoreLayout(window);
    expect(away.message).toBeNull();
    await clickTabCenter(window, initial, away);
    expectAlertLayout(await restoreLayout(window), outer);
    expect(projectWrites(writes)).toEqual([]);
    expect(submits).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("a transient resend refusal keeps the pending original fenced across tabs and native Quit", async () => {
  const window = await desk.open();
  const original = barrier();
  const captured = barrier();
  const resendCaptured = barrier();
  const releaseRefusal = barrier();
  try {
    const { first } = await twoSaves(window);
    const dirty = await refret(window, "2", "5");
    const managedId = dirty.score.session;
    const scratch = await answer<Page>(await send(window, "", () => button(window, "New score").click(), "open"));
    await window.settle();
    await window.change("7");
    const tab = (id: string) => window.page.locator(`[role=tab][data-document="${id}"]`);
    await tab(managedId).click();
    await window.settle();
    const projects = watch(window);
    const requests: unknown[] = [];
    await window.page.route("**/session", async (route) => {
      if (!matches(route.request(), "restoreVersion")) return route.continue();
      requests.push(route.request().postDataJSON());
      if (requests.length === 1) {
        captured.release();
        await original.wait;
        return route.continue();
      }
      resendCaptured.release();
      await releaseRefusal.wait;
      await route.fulfill({
        json: { error: { reason: "projectStorageFailed", message: "The project could not be stored." } },
      });
    });
    await openRestore(window, first.version);
    await window.page.clock.install();
    await dialog(window).getByRole("button", { name: "Restore Save", exact: true }).click();
    await captured.wait;
    await window.page.clock.fastForward(5000);
    await expect.poll(() => checkRestore(window).isEnabled()).toBe(true);
    const refused = send(window, "restoreVersion", () => checkRestore(window).click());
    await resendCaptured.wait;
    await window.page.clock.fastForward(5000);
    await expect.poll(() => checkRestore(window).isDisabled()).toBe(true);
    expect(await window.page.getByText(/Both Restore requests are still pending/u).count()).toBeGreaterThan(0);
    releaseRefusal.release();
    expect(await (await refused).json()).toMatchObject({ error: { reason: "projectStorageFailed" } });
    await expect.poll(() => checkRestore(window).isEnabled()).toBe(true);
    await window.page.evaluate(() => globalThis.dispatchEvent(new Event("tooloud-close-request")));
    await window.page.keyboard.press("Control+Tab");
    expect(await tab(managedId).getAttribute("aria-selected")).toBe("true");
    expect(await tab(scratch.score.session).getAttribute("aria-selected")).toBe("false");
    expect(
      projects.filter((request) => matches(request, "closeProject") || matches(request, "leaveUncertain")),
    ).toEqual([]);
    expect(await frets(window)).toEqual(["5"]);

    const accepted = window.page.waitForResponse((response) => matches(response.request(), "restoreVersion"));
    original.release();
    expect((await answer<RestoreVersionResult>(await accepted)).reply.change.kind).toBe("edited");
    await window.settle();
    expect(await frets(window)).toEqual(["0"]);
    expect(await window.page.getByText(/The Restore result is unknown/u).count()).toBe(0);
    expect(requests).toHaveLength(2);
    expect(requests[1]).toEqual(requests[0]);
    await tab(scratch.score.session).click();
    await window.settle();
    expect(await frets(window)).toEqual(["7"]);
  } finally {
    original.release();
    releaseRefusal.release();
    await window.page.close();
  }
});

test("a malformed accepted Page keeps the exact check available after a real commit", async () => {
  const window = await desk.open();
  try {
    const { first } = await twoSaves(window);
    await refret(window, "2", "5");
    let captured = false;
    const requests = watch(window);
    await window.page.route("**/session", async (route) => {
      if (captured || !matches(route.request(), "restoreVersion")) return route.continue();
      captured = true;
      const response = await route.fetch();
      const reply = await answer<RestoreVersionResult>(response);
      expect(reply.reply.change.kind).toBe("edited");
      const cell = firstCell(reply.page);
      if (cell?.kind !== "notes") throw new Error("Missing Restore note.");
      Reflect.deleteProperty(cell, "notes");
      await route.fulfill({ json: { ok: reply } });
    });
    await openRestore(window, first.version);
    await send(window, "restoreVersion", () => dialog(window).getByRole("button", { name: "Restore Save" }).click());
    await expect.poll(() => checkRestore(window).isEnabled()).toBe(true);
    expect(await frets(window)).toEqual(["5"]);
    await capture(window, "wide-unknown");
    const confirmed = await finishRestore(window, 1, true);
    expect(confirmed.reply.change.kind).toBe("edited");
    expect(await frets(window)).toEqual(["0"]);
    const restores = requests.filter((request) => matches(request, "restoreVersion"));
    expect(restores).toHaveLength(2);
    expect(restores[0]?.postDataJSON()).toEqual(restores[1]?.postDataJSON());
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test.each(["projectUncertain", "closedSession"] as const)(
  "Restore reports terminal %s without silently closing the document",
  async (reason) => {
    const window = await desk.open();
    try {
      const { first } = await twoSaves(window);
      const dirty = await refret(window, "2", "5");
      const requests = watch(window);
      if (reason === "closedSession") {
        await window.page.route("**/session", async (route) => {
          if (!matches(route.request(), "restoreVersion")) return route.continue();
          await route.fulfill({ json: { error: { reason, message: "The addressed project could not answer." } } });
        });
      }
      await openRestore(window, first.version);
      if (!library) throw new Error("Missing synthetic project library.");
      const projectDirectory = join(library, first.project.id);
      const displaced = join(library, `${first.project.id}-during-restore`);
      if (reason === "projectUncertain") await rename(projectDirectory, displaced);
      try {
        const response = await send(window, "restoreVersion", () =>
          dialog(window).getByRole("button", { name: "Restore Save" }).click(),
        );
        expect(await response.json()).toMatchObject({ error: { reason } });
      } finally {
        if (reason === "projectUncertain") await rename(displaced, projectDirectory);
      }
      await window.settle();
      expect(await frets(window)).toEqual(["5"]);
      expect(await checkRestore(window).count()).toBe(0);
      expect(await button(window, "Leave for recovery").count()).toBe(reason === "projectUncertain" ? 1 : 0);
      const active = window.page.locator('[role="tab"][data-document][aria-selected="true"]');
      expect(await active.getAttribute("data-document")).toBe(dirty.score.session);
      await window.page.evaluate(() => globalThis.dispatchEvent(new Event("tooloud-close-request")));
      if (reason === "projectUncertain") {
        const recovery = window.page.getByRole("dialog", { name: `Close Project ${first.project.id}?` });
        await recovery.waitFor();
        expect(await recovery.getByRole("button", { name: "Leave for recovery", exact: true }).isEnabled()).toBe(true);
        await recovery.getByRole("button", { name: "Cancel", exact: true }).click();
      } else {
        expect(await window.page.getByText(/Recovery is not guaranteed/u).count()).toBeGreaterThan(0);
        expect(await window.page.locator("dialog[open]").count()).toBe(0);
      }
      expect(await active.getAttribute("data-document")).toBe(dirty.score.session);
      expect(
        requests.filter((request) => matches(request, "closeProject") || matches(request, "leaveUncertain")),
      ).toEqual([]);
      if (reason === "projectUncertain") {
        await button(window, "Leave for recovery").click();
        const recovery = window.page.getByRole("dialog", { name: `Close Project ${first.project.id}?` });
        const closed = await answer<ProjectResult>(
          await send(window, "leaveUncertain", () =>
            recovery.getByRole("button", { name: "Leave for recovery", exact: true }).click(),
          ),
        );
        expect(closed).toMatchObject({ kind: "closed", session: dirty.score.session });
        await window.page.locator(`[data-document="${dirty.score.session}"]`).waitFor({ state: "detached" });
      }
    } finally {
      await window.page.close();
    }
  },
);

test("fret input, an owned picker and import review take precedence over Restore", async () => {
  const window = await desk.open();
  try {
    await window.change("0", "Enter");
    const saved = await save(window);
    await listVersions(window);
    await before(window).selectOption(saved.version);
    const writes = watch(window);
    await score(window).focus();
    await window.page.keyboard.press("1");
    expect(await window.page.locator(".caret.typing").innerText()).toBe("1");
    await expect.poll(() => chooseRestore(window).isDisabled()).toBe(true);
    await window.page.keyboard.press("Escape");
    await expect.poll(() => chooseRestore(window).isEnabled()).toBe(true);

    const [chooser] = await Promise.all([
      window.page.waitForEvent("filechooser"),
      button(window, "Import score…").click(),
    ]);
    await chooseRestore(window).evaluate((node: HTMLButtonElement) => node.click());
    expect(await dialog(window).count()).toBe(0);
    const fixture = fileURLToPath(new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url));
    await chooser.setFiles(fixture);
    const review = window.page.getByRole("region", { name: "Review score import" });
    await review.getByRole("button", { name: "Decline", exact: true }).waitFor({ timeout: 15_000 });
    expect(await chooseRestore(window).isDisabled()).toBe(true);
    await review.getByRole("button", { name: "Decline", exact: true }).click();
    await expect.poll(() => chooseRestore(window).isEnabled()).toBe(true);
    expect(writes.filter((request) => matches(request, "restoreVersion"))).toEqual([]);

    await chooseRestore(window).click();
    await before(window).evaluate((select: HTMLSelectElement) => {
      select.value = "";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await dialog(window).waitFor({ state: "hidden" });
    expect(writes.filter((request) => matches(request, "restoreVersion"))).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("a cross-page Before selection keeps its source and ordinal", async () => {
  const window = await desk.open();
  try {
    await window.change("0", "Enter");
    const first = await save(window);
    let latest = first;
    for (let i = 1; i < 21; i += 1) latest = await save(window);
    const dirty = await refret(window, "0", "5");
    expect((await listVersions(window)).head).toBe(latest.version);
    await send(window, "listVersions", () => button(window, "Later Saves").click());
    await before(window).selectOption(latest.version);
    await send(window, "listVersions", () => button(window, "Earlier Saves").click());
    expect(await before(window).locator("option:checked").innerText()).toBe("Save 21 · Latest");
    await chooseRestore(window, 21).click();
    const [response, result] = await Promise.all([
      window.page.waitForResponse((response) => matches(response.request(), "restoreVersion")),
      finishRestore(window, 21),
    ]);
    expect(response.request().postDataJSON()).toMatchObject({
      source: latest.version,
      head: latest.version,
      revision: dirty.score.revision,
    });
    expect(result.reply.change.kind).toBe("edited");
    expect(await frets(window)).toEqual(["0"]);
  } finally {
    await window.page.close();
  }
});

test("Restore repairs a vanished guitar lane and preserves the preview settings", async () => {
  const window = await desk.open({ width: 1370, height: 850 });
  try {
    const initial = (await window.change("0", "Enter")).page;
    const saved = await save(window);
    const global = window.page.getByRole("region", { name: "Global view", exact: true });
    if (!(await global.isVisible())) await window.togglePane("Global view");
    await global.getByRole("button", { name: "Add guitar", exact: true }).click();
    const track = window.page.getByRole("dialog", { name: "Track actions", exact: true });
    const added = await answer<Submitted>(
      await send(window, "", () => track.getByRole("button", { name: "Add guitar", exact: true }).click(), "submit"),
    );
    await window.settle();
    expect(added.page.score.parts).toHaveLength(2);
    expect(added.page.staff).not.toBe(initial.staff);
    await button(window, "Count-in").click();
    await button(window, "Metronome").click();
    const speed = window.page.getByRole("combobox", { name: "Preview speed" });
    await speed.selectOption("50");
    await listVersions(window);
    await before(window).selectOption(saved.version);
    // Keep the player at the transport preparation step, without reaching any audio scheduling.
    const preview = barrier();
    const prepared = barrier();
    await window.page.route("**/session", async (route) => {
      if (!matches(route.request(), "", "preview")) return route.continue();
      prepared.release();
      await preview.wait;
      await route.continue();
    });
    try {
      await window.page.evaluate(() => {
        class SilentContext {
          state = "running";
          sampleRate = 48_000;
          resume = async () => {};
          close = async () => {};
        }
        Object.defineProperty(globalThis, "AudioContext", { configurable: true, value: SilentContext });
      });
      await button(window, "Play MIDI preview").click();
      await prepared.wait;
      await expect.poll(() => chooseRestore(window).isDisabled()).toBe(true);
      expect(await button(window, "Stop MIDI preview").isEnabled()).toBe(true);
      await button(window, "Stop MIDI preview").click();
    } finally {
      preview.release();
    }
    await chooseRestore(window).click();
    const result = await finishRestore(window);
    expect(result.page.score.parts).toHaveLength(1);
    expect(result.page.staff).toBe(initial.staff);
    expect(firstCell(result.page)).toMatchObject({ notes: [{ stop: { string: 1, fret: 0 } }] });
    expect(await button(window, "Count-in").getAttribute("aria-pressed")).toBe("true");
    expect(await button(window, "Metronome").getAttribute("aria-pressed")).toBe("true");
    expect(await speed.inputValue()).toBe("50");
    expect(await frets(window)).toEqual(["0"]);
  } finally {
    await window.page.close();
  }
});

function notesAtStart(page: Page) {
  const cell = firstCell(page);
  return cell?.kind === "notes" ? cell.notes : [];
}

test.each(["moved string", "same string", "occupied string", "written pitch", "removed tone"] as const)(
  "Restore aligns the next edit with the restored placement after %s",
  async (scenario) => {
    const window = await desk.open();
    try {
      const removed = scenario === "removed tone";
      const chord = scenario === "occupied string";
      const staff = scenario === "written pitch";
      const opening = removed ? null : (await window.change("0", "Enter")).page;
      const originalId = opening && notesAtStart(opening)[0]?.note;
      const second = chord ? notesAtStart((await window.change("ArrowDown", "4", "Enter")).page)[1] : undefined;
      if (chord && !second) throw new Error("Missing the second chord tone.");
      const saved = await save(window);
      if (chord) await window.change("Delete");
      if (!removed) await window.click((await window.frets()).find(({ text }) => text === "0"));
      const working = removed
        ? (await window.change("ArrowDown", "5", "Enter")).page
        : scenario === "moved string" || chord
          ? (await window.change("Alt+ArrowDown")).page
          : await refret(window, "0", "5");
      if (staff) await window.press(window.shortcuts.staff);
      const oldNotes = notesAtStart(working);
      expect(oldNotes).toHaveLength(1);
      const gone = removed ? oldNotes[0]?.note : null;
      await openRestore(window, saved.version);
      const restore = await finishRestore(window);
      const expected = removed ? [] : chord ? [originalId, second?.note] : [originalId];
      expect(notesAtStart(restore.page).map(({ note }) => note)).toEqual(expected);
      expect(await window.text()).toMatch(
        removed ? /string 2: empty/u : staff ? /at E5: E5.*string 1 fret 0/u : /string 1: E5.*string 1 fret 0/u,
      );

      const edits = watch(window, "submit");
      await score(window).focus();
      const next = await (staff ? window.change("ArrowUp", "Enter") : window.change("2", "Enter"));
      expect(edits).toHaveLength(1);
      const nextNotes = notesAtStart(next.page);
      if (removed) {
        expect(nextNotes).toHaveLength(1);
        expect(nextNotes[0]).toMatchObject({ stop: { string: 2, fret: 2 } });
        expect(nextNotes[0]?.note).not.toBe(gone);
      } else {
        expect(nextNotes).toHaveLength(chord ? 2 : 1);
        expect(nextNotes[0]).toMatchObject(
          staff
            ? { note: originalId, written: { step: "F", octave: 5, alteration: 1 } }
            : { note: originalId, stop: { string: 1, fret: 2 } },
        );
        expect(edits[0]?.postDataJSON().intent.action.edits).toEqual([
          staff
            ? { do: "changePitch", note: originalId, pitch: { step: "F", octave: 5, alteration: 1 }, string: null }
            : { do: "changeFret", note: originalId, stop: { string: 1, fret: 2 } },
        ]);
        if (chord) expect(nextNotes[1]).toEqual(second);
      }
      const undone = await window.change(window.shortcuts.undo);
      expect(notesAtStart(undone.page)).toEqual(notesAtStart(restore.page));
      const redone = await window.change(window.shortcuts.redo);
      expect(notesAtStart(redone.page)).toEqual(nextNotes);
    } finally {
      await window.page.close();
    }
  },
);

test.each(["dirty", "clean", "historical"] as const)(
  "an exact no-op replay keeps the %s writer state and reports the accepted outcome",
  async (mode) => {
    const window = await desk.open();
    const held = barrier();
    const committed = barrier();
    try {
      const { first } = await twoSaves(window);
      const working = (await window.change(window.shortcuts.undo)).page;
      expect(working).toMatchObject({ canRedo: true, project: { dirty: true } });
      await window.click((await window.frets())[0]);
      const placement = await window.text();
      const previewRequests = watch(window, "preview");
      const calls: unknown[] = [];
      let receipt: RestoreVersionResult["reply"] | undefined;

      await openRestore(window, first.version);
      await window.page.route("**/session", async (route) => {
        if (!matches(route.request(), "restoreVersion")) return route.continue();
        const body = route.request().postDataJSON();
        calls.push(body);
        if (calls.length > 1) return route.continue();
        const firstReply = await answer<RestoreVersionResult>(await route.fetch());
        receipt = firstReply.reply;
        expect(firstReply).toMatchObject({
          reply: { change: { kind: "unchanged" } },
          page: { project: { dirty: true } },
        });
        if (mode === "clean") {
          const saved = await answer<Extract<ProjectResult, { kind: "saved" }>>(
            await route.fetch({
              postData: {
                call: "project",
                action: "save",
                session: body.session,
                revision: body.revision,
                operation: newOperation(),
              },
            }),
          );
          expect(saved.project.dirty).toBe(false);
        } else if (mode === "historical") {
          const next = await answer<Submitted>(
            await route.fetch({
              postData: {
                call: "submit",
                intent: {
                  session: body.session,
                  expected: body.revision,
                  operation: newOperation(),
                  action: { do: "redo" },
                },
                page: body.page,
              },
            }),
          );
          expect(next.reply).toMatchObject({ change: { kind: "redone" } });
        }
        committed.release();
        await held.wait;
        await route.fulfill({ json: { ok: firstReply } });
      });
      await window.page.clock.install();
      await dialog(window).getByRole("button", { name: "Restore Save", exact: true }).click();
      await committed.wait;
      const play = async () => {
        const control = button(window, "Play MIDI preview");
        if (await control.isEnabled()) await control.click();
        await score(window).focus();
        await window.page.keyboard.press("Space");
      };
      await play();
      await window.page.clock.fastForward(5000);
      await expect.poll(() => checkRestore(window).isEnabled()).toBe(true);
      await play();
      expect(previewRequests).toHaveLength(0);
      const replay = await answer<RestoreVersionResult>(
        await send(window, "restoreVersion", () => checkRestore(window).click()),
      );
      await checkRestore(window).waitFor({ state: "detached" });
      expect(replay.reply).toEqual(receipt);
      expect(calls).toHaveLength(2);
      expect(calls[1]).toEqual(calls[0]);
      expect(
        await window.page.getByText(/The Restore result is unknown|Wait for the current Restore result/u).count(),
      ).toBe(0);
      const feedback = await window.page.locator(".song-feedback").innerText();
      if (mode === "historical") {
        expect(replay.page.score.revision).not.toBe(working.score.revision);
        expect(feedback).not.toMatch(/already matches/u);
        await expect.poll(() => frets(window)).toEqual(["2"]);
      } else {
        expect(replay.page.score.revision).toBe(working.score.revision);
        expect(replay.page.project?.dirty).toBe(mode === "dirty");
        expect(await window.text()).toBe(placement);
        expect(await button(window, "Redo").isEnabled()).toBe(true);
        expect(await libraryButton(window).getAttribute("aria-label")).toMatch(mode === "clean" ? /Saved/u : /Edited/u);
        await showLibrary(window);
        if (mode === "clean") {
          const closed = await answer<ProjectResult>(
            await send(window, "closeProject", () => button(window, "Close project…").click()),
          );
          expect(closed).toMatchObject({ kind: "closed", session: working.score.session });
        } else {
          await button(window, "Close project…").click();
          const close = window.page.getByRole("dialog", { name: `Close Project ${first.project.id}?` });
          await close.waitFor();
          await close.getByRole("button", { name: "Cancel", exact: true }).click();
        }
      }
    } finally {
      held.release();
      await window.page.close();
    }
  },
);

test("assistive invocation returns to its Restore opener unless dismissal independently moves focus", async () => {
  const window = await desk.open();
  try {
    await window.change("0", "Enter");
    const saved = await save(window);
    await listVersions(window);
    await before(window).selectOption(saved.version);
    const writes = watch(window);
    for (const cancel of ["Enter", "Escape", "new focus and Escape"]) {
      await before(window).focus();
      await chooseRestore(window).evaluate((opener: HTMLButtonElement) => opener.click());
      const close = dialog(window);
      await close.waitFor();
      expect(await focused(close.getByRole("button", { name: "Cancel", exact: true }))).toBe(true);
      if (cancel === "new focus and Escape") {
        await window.page.evaluate(() => {
          const previous = document.querySelector(".saved-versions select");
          const independent = document.querySelector<HTMLButtonElement>(".project-toggle");
          if (!previous || !independent) throw new Error("Missing focus test controls.");
          previous.addEventListener("focus", () => independent.focus(), { once: true });
        });
      }
      await window.page.keyboard.press(cancel === "Enter" ? "Enter" : "Escape");
      await close.waitFor({ state: "detached" });
      if (cancel === "new focus and Escape") await expect.poll(() => focused(libraryButton(window))).toBe(true);
      else await expect.poll(() => focused(chooseRestore(window))).toBe(true);
    }
    expect(writes.filter((request) => matches(request, "restoreVersion"))).toEqual([]);
  } finally {
    await window.page.close();
  }
});
