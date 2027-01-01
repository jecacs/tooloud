import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Locator, Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type {
  GuitarPreset,
  Intent,
  Page,
  PageRequest,
  ProjectResult,
  StructureAction,
  Submitted,
} from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-track-window-"));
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
const track = (window: Window) => window.page.getByRole("tabpanel", { name: "Track", exact: true });
const sheet = (window: Window) => window.page.getByRole("application", { name: "Score", exact: true });
const opener = (window: Window) => track(window).getByRole("button", { name: "Track actions", exact: true });
const menu = (window: Window) => window.page.getByRole("dialog", { name: "Track actions", exact: true });
const confirmation = (window: Window) => window.page.getByRole("dialog", { name: /^Delete track \d+\?$/ });
const globalView = (window: Window) => window.page.getByRole("region", { name: "Global view", exact: true });
const addOpener = (window: Window) => globalView(window).getByRole("button", { name: "Add guitar", exact: true });
const map = (window: Window) => globalView(window).getByRole("navigation", { name: "Score bar map", exact: true });
const rowOpener = (window: Window, name: string) =>
  map(window).getByRole("button", { name: `Track actions for ${name}`, exact: true });
const rowMenu = (window: Window, name: string) =>
  window.page.getByRole("dialog", { name: `Track actions for ${name}`, exact: true });
const activeTab = (window: Window) =>
  window.page.getByRole("tablist", { name: "Open scores" }).getByRole("tab", {
    selected: true,
  });

async function actions(window: Window) {
  await expect.poll(() => opener(window).isEnabled()).toBe(true);
  await opener(window).press("Enter");
  await menu(window).waitFor();
  return menu(window);
}

async function rowActions(window: Window, name: string) {
  const control = rowOpener(window, name);
  await expect.poll(() => control.isEnabled()).toBe(true);
  await control.press("Enter");
  await rowMenu(window, name).waitFor();
  return rowMenu(window, name);
}

function focused(locator: Locator) {
  return locator.evaluate((element) => element === document.activeElement);
}

function deferred() {
  let release = () => {};
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { wait, release };
}

function hit(locator: Locator) {
  return locator.evaluate((element) => {
    const { x, y, width, height } = element.getBoundingClientRect();
    return element.contains(document.elementFromPoint(x + width / 2, y + height / 2));
  });
}

function capture(window: Window, name: string) {
  const directory = process.env.TOO_LOUD_TRACK_CAPTURES;
  return directory && window.page.screenshot({ path: join(directory, `${name}.png`) });
}

async function responseFor(window: Window, call: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (!response.url().endsWith("/session")) return false;
      const request = response.request().postDataJSON();
      return request.call === call && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  return response;
}

async function answer<T>(response: Pick<Response, "json">): Promise<T> {
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  return result.ok;
}

async function submitted(window: Window, run: () => Promise<unknown>) {
  const ok = await answer<Submitted>(await responseFor(window, "submit", run));
  expect(ok.reply.result).toBe("done");
  await window.settle();
  return ok.page;
}

interface Submission {
  readonly intent: Intent;
  readonly page: PageRequest;
}

function checkStructure(request: Submission | undefined, source: Page, result: Page, action: StructureAction) {
  const stop = source.stops[source.caret];
  if (!stop) throw new Error("Missing source placement.");
  expect(request?.intent).toEqual({
    session: source.score.session,
    expected: source.score.revision,
    operation: expect.stringMatching(/^[0-9a-f]{32}$/u),
    action,
  });
  expect(request?.page).toMatchObject({
    first: source.score.measures[0]?.number,
    count: 16,
    staff: source.staff,
    voice: source.voice,
    caret: { measure: stop.measure, onset: stop.onset },
  });
  expect(result.lastOperation).toBe(request?.intent.operation);
  expect(result.score.session).toBe(source.score.session);
  expect(BigInt(result.score.revision)).toBe(BigInt(source.score.revision) + 1n);
  expect(result.stops[result.caret]).toMatchObject({ measure: stop.measure, onset: stop.onset });
}

function submissions(window: Window) {
  const calls: Submission[] = [];
  window.page.on("request", (request) => {
    if (!request.url().endsWith("/session")) return;
    const call = request.postDataJSON();
    if (call.call === "submit") calls.push({ intent: call.intent, page: call.page });
  });
  return calls;
}

async function goTo(window: Window, bar: number) {
  return answer<Page>(await responseFor(window, "read", () => window.goTo(bar)));
}

async function markSection(window: Window, name: string) {
  await button(window, "Section marker").click();
  const section = window.page.getByRole("dialog", { name: "Section", exact: true });
  await section.getByRole("textbox", { name: "Name", exact: true }).fill(name);
  return submitted(window, () => section.getByRole("button", { name: "OK", exact: true }).click());
}

function written(page: Page) {
  return {
    bars: page.score.measures.map(({ number, meter, section }) => ({ number, meter, section })),
    parts: page.score.parts.map(({ instrument, staves }) => ({
      instrument,
      staves: staves.map(({ bars }) =>
        bars.map(({ voices }) =>
          voices.map(({ voice, cells }) => ({
            voice,
            events: cells.flatMap((cell) =>
              cell.kind === "notes"
                ? [
                    {
                      onset: cell.onset,
                      value: cell.value,
                      notes: cell.notes.map(({ midi, stop }) => ({ midi, stop })),
                    },
                  ]
                : [],
            ),
          })),
        ),
      ),
    })),
  };
}

async function checkFreshReopen(window: Window, first: Page, last: Page) {
  const saved = await answer<ProjectResult>(
    await responseFor(window, "project", () => button(window, "Save project").click(), "save"),
  );
  if (saved.kind !== "saved") throw new Error("Missing Save receipt.");
  await window.settle();
  expect(saved.project.dirty).toBe(false);
  const modifier = window.shortcuts.undo.split("+")[0];
  const closed = await responseFor(window, "project", () => window.press(`${modifier}+w`), "closeProject");
  expect(await answer<ProjectResult>(closed)).toEqual({ kind: "closed", session: last.score.session });
  const freshDesk = await Desk.start();
  try {
    const fresh = await freshDesk.open({ width: 1024, height: 800 });
    await button(fresh, /^Project library,/).click();
    const opened = await responseFor(
      fresh,
      "project",
      () => button(fresh, `Open Project ${saved.project.id}`).click(),
      "open",
    );
    const result = await answer<ProjectResult>(opened);
    if (result.kind !== "opened") throw new Error("Missing fresh Open receipt.");
    expect(await opened.request().headerValue("x-client")).not.toBe(await closed.request().headerValue("x-client"));
    expect(result.page.score.session).not.toBe(last.score.session);
    expect(result.page).toMatchObject({ canUndo: false, project: { id: saved.project.id, dirty: false } });
    expect(written(result.page)).toEqual(written(first));
    expect(result.page.staff).toBe(result.page.score.parts[0]?.staves[0]?.staff);
    expect(result.page.voice).toBe(1);
    expect(result.page.stops[result.page.caret]).toMatchObject({ number: 1, beat: "1" });
    await fresh.settle();
    expect(await activeTab(fresh).getAttribute("data-document")).toBe(result.page.score.session);
    expect(await fresh.text()).toMatch(/^Bar 1, beat 1, /);
    expect(written(await goTo(fresh, 17))).toEqual(written(last));
    const closedFresh = await responseFor(fresh, "project", () => fresh.press(`${modifier}+w`), "closeProject");
    expect(await answer<ProjectResult>(closedFresh)).toEqual({ kind: "closed", session: result.page.score.session });
    expect(fresh.complaints).toEqual([]);
  } finally {
    await freshDesk.end();
  }
}

async function add(window: Window, preset: GuitarPreset) {
  const dialog = await actions(window);
  await dialog.getByRole("combobox", { name: "Guitar preset", exact: true }).selectOption(preset);
  return submitted(window, () => dialog.getByRole("button", { name: "Add guitar", exact: true }).click());
}

const ids = (page: Page) => page.score.parts.map(({ part }) => part);
const notes = (part: Page["score"]["parts"][number] | undefined) =>
  part?.staves.flatMap(({ bars }) =>
    bars.flatMap(({ voices }) =>
      voices.flatMap(({ cells }) =>
        cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes.map(({ note }) => note) : [])),
      ),
    ),
  );

test("the Global view heading adds a nine-string guitar at the current bar with the inspector closed", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await window.togglePane("Inspector");
    const original = await goTo(window, 17);
    expect(await window.text()).toMatch(/^Bar 17, beat 1, /);
    expect(await track(window).isVisible()).toBe(false);
    expect(
      await globalView(window)
        .getByRole("rowheader", { name: /^Guitar [12]$/ })
        .count(),
    ).toBe(2);
    expect(await addOpener(window).count(), "Global view heading Add guitar opener is missing").toBe(1);
    const marked = await markSection(window, "Refrain");
    expect(marked.score.measures.find(({ number }) => number === 17)?.section).toBe("Refrain");
    const calls = submissions(window);
    await addOpener(window).press("Enter");
    const preset = menu(window).getByRole("combobox", { name: "Guitar preset", exact: true });
    expect(await focused(preset)).toBe(true);
    await page.keyboard.press("Escape");
    await menu(window).waitFor({ state: "detached" });
    expect(await focused(addOpener(window))).toBe(true);
    expect(calls).toEqual([]);
    await addOpener(window).press("Space");
    await preset.selectOption("electricGuitar9");
    const result = await submitted(window, () =>
      menu(window).getByRole("button", { name: "Add guitar", exact: true }).click(),
    );
    const added = result.score.parts[2];
    expect(result.score.parts).toHaveLength(3);
    expect(result.staff).toBe(added?.staves[0]?.staff);
    expect(result.voice).toBe(1);
    expect(notes(added)).toEqual([]);
    expect(added?.instrument.kind === "fretted" && added.instrument.strings).toHaveLength(9);
    expect(result.score.parts.slice(0, 2)).toEqual(original.score.parts);
    expect(result.score.measures).toEqual(marked.score.measures);
    const first = original.score.parts[0];
    if (!first) throw new Error("Missing first guitar.");
    expect(calls).toHaveLength(1);
    checkStructure(calls[0], marked, result, { do: "addGuitar", part: first.part, preset: "electricGuitar9" });
    expect(await window.text()).toMatch(/^Bar 17, beat 1, /);
    expect(await window.hasFocus()).toBe(true);
    await capture(window, "wide-global-added");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("track actions add blank presets, move a populated sparse voice and confirm the named deletion", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const marked = await markSection(window, "Two guitars");
    expect(marked.score.measures[0]?.section).toBe("Two guitars");
    const documentId = await activeTab(window).getAttribute("data-document");
    const initial = await actions(window);
    expect(
      await initial
        .getByRole("option")
        .evaluateAll((options) => options.map((option) => (option as HTMLOptionElement).value)),
    ).toEqual(["guitar", "electricGuitar6", "electricGuitar7", "electricGuitar8", "electricGuitar9", "bass4"]);
    expect(await initial.getByRole("button", { name: "Move up" }).isDisabled()).toBe(true);
    await initial.getByRole("button", { name: "Close", exact: true }).click();
    const standard = await add(window, "guitar");
    const electric = await add(window, "electricGuitar9");
    expect(await activeTab(window).getAttribute("data-document")).toBe(documentId);
    const [first, middle, third, fourth] = electric.score.parts;
    if (!first || !middle || !third || !fourth) throw new Error("Missing original or appended track.");
    expect(electric.score.measureCount).toBe(20);
    expect(notes(first)).toHaveLength(1);
    expect(notes(middle)).toHaveLength(2);
    expect(notes(third)).toEqual([]);
    expect(notes(fourth)).toEqual([]);
    expect(third.instrument).toMatchObject({ kind: "fretted", highestFret: 22 });
    expect(fourth.instrument).toMatchObject({
      kind: "fretted",
      highestFret: 24,
      electricGuitar: true,
      strings: expect.any(Array),
    });
    expect(fourth.instrument.kind === "fretted" && fourth.instrument.strings).toHaveLength(9);
    expect(ids(standard)).toEqual([first.part, middle.part, third.part]);
    expect(electric.staff).toBe(fourth.staves[0]?.staff);

    await track(window).getByRole("button", { name: "Select track 2", exact: true }).click();
    await window.settle();
    const voice4 = button(window, "Voice 4");
    await expect.poll(() => voice4.isEnabled()).toBe(true);
    const slot = await submitted(window, () => voice4.click());
    expect(slot.voice).toBe(4);
    await window.goTo(20);
    await sheet(window).focus();
    await window.press("ArrowDown");
    const offPage = await window.change("7", "Enter");
    const offPageNote = notes(offPage.page.score.parts[1])?.at(-1);
    expect(offPageNote).toBeTruthy();
    const beforeMove = await goTo(window, 1);
    await sheet(window).focus();
    const global = page.getByRole("region", { name: "Global view" });
    const row2 = global.getByRole("rowheader", { name: "Guitar 2", exact: true });
    const solo2 = row2.getByRole("button", { name: "Solo track 2 (Guitar 2)", exact: true });
    await solo2.click();
    await row2.getByRole("slider", { name: "Preview pan for track 2 (Guitar 2)" }).press("End");
    const activityBefore = await global
      .getByRole("button", { name: "Go to track 2 bar 1", exact: true })
      .getAttribute("aria-description");
    const calls = submissions(window);
    const move = await rowActions(window, "Guitar 2");
    expect(await focused(move.getByRole("button", { name: "Move up", exact: true }))).toBe(true);
    expect(
      await page
        .locator('.track-actions-opener[aria-expanded="true"]')
        .evaluateAll((buttons) => buttons.map((button) => button.getAttribute("aria-label"))),
    ).toEqual(["Track actions for Guitar 2"]);
    const moved = await submitted(window, () => move.getByRole("button", { name: "Move down", exact: true }).click());
    checkStructure(calls[0], beforeMove, moved, { do: "movePart", part: middle.part, direction: "down" });
    expect(ids(moved)).toEqual([first.part, third.part, middle.part, fourth.part]);
    expect([moved.staff, moved.voice]).toEqual([middle.staves[0]?.staff, 4]);
    expect(notes(moved.score.parts[2])).toEqual(notes(middle));
    expect(
      await global.getByRole("button", { name: "Go to track 3 bar 1", exact: true }).getAttribute("aria-description"),
    ).toBe(activityBefore);
    const row3 = global.getByRole("rowheader", { name: "Guitar 3", exact: true });
    const solo3 = row3.getByRole("button", { name: "Solo track 3 (Guitar 3)", exact: true });
    expect(await solo3.getAttribute("aria-pressed")).toBe("true");
    expect(await row3.getByRole("slider", { name: "Preview pan for track 3 (Guitar 3)" }).inputValue()).toBe("100");
    expect(await row2.getByRole("slider", { name: "Preview pan for track 2 (Guitar 2)" }).inputValue()).toBe("0");

    await sheet(window).focus();
    await window.press(window.shortcuts.extendBars);
    const range = page.getByRole("status", { name: "Bar action scope", exact: true });
    const rangeText = await range.innerText();
    expect(rangeText).toMatch(/bars 1[–-]2/);
    await track(window).getByRole("button", { name: "Select track 1", exact: true }).click();
    await window.settle();
    expect(await button(window, "Voice 1").getAttribute("aria-current")).toBe("true");
    expect(await range.innerText()).toBe(rangeText);
    expect(await opener(window).isDisabled()).toBe(true);
    expect(await addOpener(window).isDisabled()).toBe(true);
    expect(await rowOpener(window, "Guitar 1").isDisabled()).toBe(true);
    await sheet(window).focus();
    await window.press("Escape");
    const beforeDelete = await answer<Page>(
      await responseFor(window, "read", () =>
        track(window).getByRole("button", { name: "Select track 3", exact: true }).click(),
      ),
    );
    await window.settle();

    let dialog = await rowActions(window, "Guitar 3");
    await dialog.getByRole("button", { name: "Delete track", exact: true }).click();
    const confirm = confirmation(window);
    expect(await confirm.innerText()).toMatch(/Guitar 3.*every note.*all bars.*shared bar grid/s);
    expect(
      await confirm
        .getByRole("button", { name: "Cancel", exact: true })
        .evaluate((element) => element === document.activeElement),
    ).toBe(true);
    await capture(window, "wide-global-delete");
    await page.keyboard.press("Escape");
    await confirm.waitFor({ state: "detached" });
    expect(await focused(rowOpener(window, "Guitar 3"))).toBe(true);
    expect(calls).toHaveLength(1);

    dialog = await rowActions(window, "Guitar 3");
    await dialog.getByRole("button", { name: "Delete track", exact: true }).click();
    const deleted = await submitted(window, () => confirm.getByRole("button", { name: "Delete", exact: true }).click());
    expect(calls).toHaveLength(2);
    checkStructure(calls[1], beforeDelete, deleted, { do: "deletePart", part: middle.part, confirmed: true });
    expect(calls[0]?.intent.operation).not.toBe(calls[1]?.intent.operation);
    expect(ids(deleted)).toEqual([first.part, third.part, fourth.part]);
    expect(deleted.staff).toBe(fourth.staves[0]?.staff);
    expect(deleted.voice).toBe(1);
    expect(deleted.score.measures).toEqual(electric.score.measures);
    expect(
      await global
        .getByRole("button", { name: /^Solo track/ })
        .evaluateAll((items) => items.every((item) => item.getAttribute("aria-pressed") === "false")),
    ).toBe(true);

    const restored = await window.change(window.shortcuts.undo);
    expect(ids(restored.page)).toEqual(ids(moved));
    expect(await solo3.getAttribute("aria-pressed")).toBe("false");
    expect(await row3.getByRole("slider", { name: "Preview pan for track 3 (Guitar 3)" }).inputValue()).toBe("0");
    await track(window).getByRole("button", { name: "Select track 3", exact: true }).click();
    await window.settle();
    const [last] = await Promise.all([
      page.waitForResponse(
        (response) => response.url().endsWith("/session") && response.request().postDataJSON().call === "read",
      ),
      window.goTo(20),
    ]);
    const { ok: lastPage } = (await last.json()) as { ok: Page };
    expect(notes(lastPage.score.parts[2])).toContain(offPageNote);
    const redone = await window.change(window.shortcuts.redo);
    expect(ids(redone.page)).toEqual(ids(deleted));
    expect(redone.page.score.measureCount).toBe(20);
    await window.goTo(20);
    const savedFirst = await goTo(window, 1);
    const savedLast = await goTo(window, 17);
    await checkFreshReopen(window, savedFirst, savedLast);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("minimum-size window keeps the eight-track switcher and honours both track limits", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  try {
    await window.choose("longGuitar");
    await window.togglePane("Global view");
    const onlyRow = await rowActions(window, "Guitar");
    expect(await focused(onlyRow.getByRole("button", { name: "Close", exact: true }))).toBe(true);
    for (const name of ["Move up", "Move down", "Delete track"]) {
      expect(await onlyRow.getByRole("button", { name, exact: true }).isDisabled()).toBe(true);
    }
    await page.keyboard.press("Escape");
    await window.togglePane("Global view");
    await window.togglePane("Inspector");
    let dialog = await actions(window);
    for (const name of ["Move up", "Move down", "Delete track"]) {
      expect(await dialog.getByRole("button", { name, exact: true }).isDisabled()).toBe(true);
    }
    await page.keyboard.press("Escape");
    for (let count = 2; count <= 8; count += 1) {
      const result = await add(window, count === 8 ? "electricGuitar8" : "guitar");
      expect(result.score.parts).toHaveLength(count);
    }
    dialog = await actions(window);
    expect(await dialog.getByRole("button", { name: "Add guitar", exact: true }).isDisabled()).toBe(true);
    expect(await dialog.getByRole("button", { name: "Move down", exact: true }).isDisabled()).toBe(true);
    expect(await focused(dialog.getByRole("button", { name: "Move up", exact: true }))).toBe(true);
    await page.keyboard.press("Escape");
    await window.togglePane("Inspector");
    const fallback = page.locator(".document-strip .track-buttons");
    const first = fallback.getByRole("button", { name: "Select track 1", exact: true });
    const last = fallback.getByRole("button", { name: "Select track 8", exact: true });
    expect(await last.getAttribute("aria-pressed")).toBe("true");
    await first.focus();
    expect(await first.evaluate((element) => element === document.activeElement)).toBe(true);
    await page.keyboard.press("Enter");
    await window.settle();
    expect(await first.getAttribute("aria-pressed")).toBe("true");
    expect(await last.getAttribute("aria-pressed")).toBe("false");
    await last.focus();
    expect(await last.evaluate((element) => element === document.activeElement)).toBe(true);
    await page.keyboard.press("Space");
    await window.settle();
    expect(await first.getAttribute("aria-pressed")).toBe("false");
    expect(await last.getAttribute("aria-pressed")).toBe("true");
    await window.togglePane("Global view");
    expect(await addOpener(window).isDisabled()).toBe(true);
    const heading = globalView(window).getByRole("heading", { name: "Global view", exact: true });
    expect(
      await heading.evaluate((element) => {
        const text = document.createRange();
        text.selectNodeContents(element);
        return new Set(Array.from(text.getClientRects(), ({ top }) => top)).size;
      }),
    ).toBe(1);
    expect(await hit(addOpener(window))).toBe(true);
    expect(await map(window).getByRole("rowheader").count()).toBe(8);
    const lastRow = rowOpener(window, "Electric 8 8");
    await map(window).evaluate((element) => {
      element.scrollTop = element.scrollHeight;
    });
    expect(await map(window).evaluate((element) => element.scrollTop)).toBeGreaterThan(0);
    expect(await hit(lastRow)).toBe(true);
    const lastLabel = map(window).getByRole("button", { name: "Select track 8", exact: true });
    expect((await lastLabel.boundingBox())?.width).toBeGreaterThan(45);
    const lastBox = await lastLabel.boundingBox();
    expect((lastBox?.x ?? 0) + (lastBox?.width ?? 0)).toBeLessThan((await lastRow.boundingBox())?.x ?? 0);
    const lastPan = map(window).getByRole("slider", { name: "Preview pan for track 8 (Electric 8 8)", exact: true });
    expect(await hit(lastPan)).toBe(true);
    await lastPan.press("Home");
    expect(await lastPan.inputValue()).toBe("-100");
    await capture(window, "compact-global-eight-tracks");
    const lastActions = await rowActions(window, "Electric 8 8");
    expect(await focused(lastActions.getByRole("button", { name: "Move up", exact: true }))).toBe(true);
    expect(await lastActions.getByRole("button", { name: "Move down", exact: true }).isDisabled()).toBe(true);
    await page.keyboard.press("Escape");
    expect(await focused(lastRow)).toBe(true);

    const scrollport = page.locator(".overview-map");
    const clipped = await lastRow.evaluate((element) => {
      const map = element.closest(".overview-map");
      if (!(map instanceof HTMLElement)) throw new Error("Missing track map.");
      const bottom = map.getBoundingClientRect().top + map.clientTop + map.clientHeight;
      const before = element.getBoundingClientRect();
      map.scrollTop -= Math.ceil(bottom - (before.top + before.height / 2));
      const row = element.getBoundingClientRect();
      return { x: row.left + row.width / 2, y: (row.top + bottom) / 2, bottom, top: row.top, end: row.bottom };
    });
    expect(clipped.top).toBeLessThan(clipped.bottom);
    expect(clipped.end).toBeGreaterThan(clipped.bottom);
    expect(
      await lastRow.evaluate((element, { x, y }) => element.contains(document.elementFromPoint(x, y)), clipped),
    ).toBe(true);
    const origin = await window.text();
    await page.mouse.click(clipped.x, clipped.y);
    await window.settle();
    const clippedActions = page.getByRole("dialog", { name: "Track actions for Electric 8 8", exact: true });
    expect.soft(await clippedActions.isVisible()).toBe(true);
    expect(await window.text()).toBe(origin);
    await page.keyboard.press("Escape");
    await scrollport.evaluate((element) => {
      element.scrollTop = element.scrollHeight;
    });

    await rowActions(window, "Electric 8 8");
    const edgeOffset = await scrollport.evaluate((element) => {
      element.scrollTop -= 16;
      return element.scrollTop;
    });
    await page.keyboard.press("Escape");
    expect(await focused(window.paneToggle("Global view"))).toBe(true);
    expect(await hit(lastRow)).toBe(false);
    expect(await scrollport.evaluate((element) => element.scrollTop)).toBe(edgeOffset);
    await scrollport.evaluate((element) => {
      element.scrollTop = 0;
    });
    const firstLabel = map(window).getByRole("button", { name: "Select track 1", exact: true });
    await firstLabel.click();
    await window.settle();
    const firstActions = await rowActions(window, "Guitar 1");
    await firstActions.getByRole("button", { name: "Delete track", exact: true }).click();
    const calls = submissions(window);
    const offset = await scrollport.evaluate((element) => {
      element.scrollTop = 20;
      element.addEventListener("focusin", () => {
        element.setAttribute("data-focused-while-clipped", "true");
      });
      return element.scrollTop;
    });
    expect(offset).toBe(20);
    const confirm = confirmation(window);
    await confirm.getByRole("button", { name: "Delete", exact: true }).click();
    expect.soft(await confirm.getByRole("alert").isVisible()).toBe(true);
    if (await confirm.isVisible()) {
      expect(await confirm.getByRole("alert").innerText()).toContain("reopen Track actions");
      await confirm.getByRole("button", { name: "Cancel", exact: true }).click();
    }
    await confirm.waitFor({ state: "detached" });
    expect(await focused(window.paneToggle("Global view"))).toBe(true);
    expect(await hit(rowOpener(window, "Guitar 1"))).toBe(false);
    expect(await scrollport.evaluate((element) => element.scrollTop)).toBe(offset);
    expect(await scrollport.getAttribute("data-focused-while-clipped")).toBeNull();
    expect(calls).toEqual([]);

    const edges = globalView(window).getByRole("navigation", { name: "Bar window", exact: true });
    const lastBar = edges.getByRole("button", { name: "Last bar in the score", exact: true });
    const timeline = globalView(window).getByRole("button", { name: "Whole-score activity", exact: true });
    await lastBar.focus();
    await page.keyboard.press("Tab");
    expect(await focused(timeline)).toBe(true);
    await expect.poll(() => timeline.isEnabled()).toBe(true);
    await page.keyboard.press("End");
    await page.keyboard.press("Enter");
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 256, beat 1, /);
    expect(await lastBar.isDisabled()).toBe(true);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(720);
    await page.setViewportSize({ width: 1024, height: 800 });
    await window.settle();
    const firstBar = edges.getByRole("button", { name: "First bar in the score", exact: true });
    await firstBar.click();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 1, beat 1, /);
    expect(await firstBar.isDisabled()).toBe(true);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(1024);
    await capture(window, "medium-global-eight-tracks");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

function secondaryClick(locator: Locator) {
  return locator.evaluate((element) =>
    element.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 })),
  );
}

test("Global view actions follow only the active row and refuse conflicting input", async () => {
  const window = await desk.open({ width: 1024, height: 800 });
  const { page } = window;
  try {
    const original = await answer<Page>(await responseFor(window, "open", () => window.choose("guitarDuo")));
    const originalText = await window.text();
    const first = map(window).getByRole("button", { name: "Select track 1", exact: true });
    const second = map(window).getByRole("button", { name: "Select track 2", exact: true });
    const cell = map(window).getByRole("button", { name: "Go to track 1 bar 1", exact: true });
    const calls: string[] = [];
    page.on("request", (request) => {
      if (!request.url().endsWith("/session")) return;
      const { call } = request.postDataJSON();
      if (call === "read" || call === "submit") calls.push(call);
    });
    const openers = page.locator(".global-view .track-actions-opener");
    for (const foreign of [
      second,
      cell,
      map(window).getByRole("button", { name: "Mute track 1 (Guitar 1)", exact: true }),
      map(window).getByRole("slider", { name: "Preview pan for track 1 (Guitar 1)", exact: true }),
      globalView(window).getByRole("button", { name: "Whole-score activity", exact: true }),
      globalView(window).getByRole("button", { name: "Last bar in the score", exact: true }),
    ]) {
      expect(await secondaryClick(foreign)).toBe(true);
    }
    expect(await first.getAttribute("aria-pressed")).toBe("true");
    expect(await second.getAttribute("aria-pressed")).toBe("false");
    expect(await window.text()).toBe(originalText);
    expect(await page.locator("dialog[open]").count()).toBe(0);
    expect(calls).toEqual([]);
    for (const control of [addOpener(window), rowOpener(window, "Guitar 1")]) {
      for (const input of [
        { key: "Enter", repeat: true },
        { key: " ", isComposing: true },
      ]) {
        expect(
          await control.evaluate(
            (element, input) =>
              element.dispatchEvent(new KeyboardEvent("keydown", { ...input, bubbles: true, cancelable: true })),
            input,
          ),
        ).toBe(false);
      }
    }
    expect(await page.locator("dialog[open]").count()).toBe(0);

    await sheet(window).focus();
    await window.press("2");
    expect(await page.locator(".caret.typing").innerText()).toBe("2");
    expect(await addOpener(window).isDisabled()).toBe(true);
    expect(await secondaryClick(first)).toBe(true);
    expect(await page.locator(".caret.typing").innerText()).toBe("2");
    await sheet(window).focus();
    await window.press("Escape");

    await button(window, "Bar").click();
    await page.getByRole("menu").waitFor();
    expect(await secondaryClick(first)).toBe(true);
    await openers.first().evaluate((element: HTMLButtonElement) => element.click());
    expect(await page.getByRole("menu").isVisible()).toBe(true);
    expect(await page.locator("dialog[open]").count()).toBe(0);
    await page.keyboard.press("Escape");

    await cell.hover();
    await page.mouse.down();
    expect(await addOpener(window).isDisabled()).toBe(true);
    expect(await secondaryClick(first)).toBe(true);
    await page.mouse.up();
    await window.settle();

    await page.evaluate(() => {
      class SilentPreview extends OfflineAudioContext {
        private phase: AudioContextState = "suspended";

        constructor() {
          super(2, 48_000, 48_000);
        }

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
      Object.defineProperty(globalThis, "AudioContext", { value: SilentPreview });
    });
    await button(window, "Play MIDI preview").click();
    await globalView(window).getByText("Playing 1", { exact: true }).waitFor();
    expect(await addOpener(window).isDisabled()).toBe(true);
    expect(await secondaryClick(first)).toBe(true);
    await button(window, "Stop MIDI preview").click();
    await window.settle();
    expect(calls).toEqual([]);

    await first.click({ button: "right" });
    const firstActions = rowMenu(window, "Guitar 1");
    expect(await focused(firstActions.getByRole("button", { name: "Move down", exact: true }))).toBe(true);
    await page.keyboard.press("Escape");
    expect(await focused(rowOpener(window, "Guitar 1"))).toBe(true);
    expect(calls).toEqual([]);

    const selected = await answer<Page>(await responseFor(window, "read", () => second.click()));
    await window.settle();
    expect(selected.staff).toBe(original.score.parts[1]?.staves[0]?.staff);
    expect(selected.score.revision).toBe(original.score.revision);
    expect(await first.getAttribute("aria-pressed")).toBe("false");
    expect(await second.getAttribute("aria-pressed")).toBe("true");
    expect(await rowOpener(window, "Guitar 1").count()).toBe(0);
    expect(await secondaryClick(first)).toBe(true);
    await second.click({ button: "right" });
    const other = rowMenu(window, "Guitar 2");
    expect(await focused(other.getByRole("button", { name: "Move up", exact: true }))).toBe(true);
    await other.getByRole("button", { name: "Delete track", exact: true }).click();
    expect(await confirmation(window).innerText()).toContain("Delete track 2, “Guitar 2”");
    await confirmation(window).getByRole("button", { name: "Cancel", exact: true }).click();
    expect(await focused(rowOpener(window, "Guitar 2"))).toBe(true);
    expect(await window.text()).toBe(originalText);
    expect(calls).toEqual(["read"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a lost delete remains checkable after resize and recovers the same Rust receipt", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  const deliver = deferred();
  try {
    const original = await answer<Page>(await responseFor(window, "open", () => window.choose("guitarDuo")));
    const dialog = await rowActions(window, "Guitar 1");
    const calls: Submission[] = [];
    const acknowledged: Submitted[] = [];
    let pass = false;
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request.call === "submit" && request.intent.action.do === "deletePart") {
        calls.push({ intent: request.intent, page: request.page });
        const response = await route.fetch();
        const { ok } = (await response.json()) as { ok: Submitted };
        acknowledged.push(ok);
        if (calls.length === 1) await deliver.wait;
        if (pass) await route.fulfill({ response });
        else await route.fulfill({ status: 200, json: { ok: null } });
      } else if (request.call === "read" && !pass && calls.length > 0) {
        await route.fulfill({ status: 200, json: { ok: null } });
      } else {
        await route.continue();
      }
    });
    await dialog.getByRole("button", { name: "Delete track", exact: true }).click();
    await confirmation(window).getByRole("button", { name: "Delete", exact: true }).click();
    await expect.poll(() => acknowledged.length).toBe(1);
    expect(await addOpener(window).isDisabled()).toBe(true);
    expect(await rowOpener(window, "Guitar 1").isDisabled()).toBe(true);
    expect(await page.locator('.track-actions-opener[aria-expanded="true"]').count()).toBe(0);
    deliver.release();
    const check = button(window, "Check edit result");
    await check.waitFor();
    expect(calls).toHaveLength(2);
    expect(calls[0]).toEqual(calls[1]);
    expect(await opener(window).isDisabled()).toBe(true);
    expect(await button(window, "Voice 4").isDisabled()).toBe(true);
    expect(await button(window, "Edit capo").isDisabled()).toBe(true);
    expect(await button(window, "New score").isDisabled()).toBe(true);
    expect(await track(window).getByRole("button", { name: "Select track 2" }).count()).toBe(1);
    await page.keyboard.press("Escape");
    await page.setViewportSize({ width: 720, height: 480 });
    await track(window).waitFor({ state: "hidden" });
    expect(await track(window).isVisible()).toBe(false);
    expect(await check.isVisible()).toBe(true);
    pass = true;
    await check.press("Enter");
    await check.waitFor({ state: "detached" });
    await window.settle();
    expect(calls).toHaveLength(3);
    expect(calls[2]).toEqual(calls[0]);
    expect(new Set(acknowledged.map(({ page }) => page.score.revision)).size).toBe(1);
    expect(new Set(acknowledged.map(({ page }) => page.lastOperation))).toEqual(new Set([calls[0]?.intent.operation]));
    expect(acknowledged.map(({ page }) => page.score.parts.length)).toEqual([1, 1, 1]);
    const source = original.score.parts[0];
    if (!source || !acknowledged[0]) throw new Error("Missing first delete receipt.");
    checkStructure(calls[0], original, acknowledged[0].page, { do: "deletePart", part: source.part, confirmed: true });
    expect(new Set(acknowledged.map(({ page }) => page.staff))).toEqual(
      new Set([original.score.parts[1]?.staves[0]?.staff]),
    );
    expect(await window.hasFocus()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    deliver.release();
    await page.close();
  }
});

test("failed score placement and a disappearing Global view retire their unsubmitted actions", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await button(window, "Fixed page width").click();
    await window.settle();
    const calls = submissions(window);
    const row = await rowActions(window, "Guitar 1");
    const score = page.locator(".sheet");
    const pan = await score.evaluate((element) => {
      element.scrollLeft = element.scrollWidth;
      return element.scrollLeft;
    });
    expect(pan).toBeGreaterThan(0);
    await window.settle();
    await row.getByRole("button", { name: "Move down", exact: true }).click();
    await row.getByRole("alert").waitFor();
    expect(calls).toEqual([]);
    await page.keyboard.press("Escape");
    expect(await focused(rowOpener(window, "Guitar 1"))).toBe(true);
    expect(await score.evaluate((element) => element.scrollLeft)).toBe(pan);

    await button(window, "Fixed page width").click();
    await window.settle();
    await actions(window);
    await page.setViewportSize({ width: 1024, height: 800 });
    await page.locator(".inspector").waitFor({ state: "detached" });
    await page.keyboard.press("Escape");
    expect(await focused(window.paneToggle("Inspector"))).toBe(true);

    await window.settle();
    await rowActions(window, "Guitar 1");
    await page.setViewportSize({ width: 720, height: 480 });
    await page.locator(".global-view").waitFor({ state: "detached" });
    await page.keyboard.press("Escape");
    await rowMenu(window, "Guitar 1").waitFor({ state: "detached" });
    expect(await focused(window.paneToggle("Global view"))).toBe(true);
    expect(await window.paneToggle("Global view").getAttribute("aria-pressed")).toBe("false");
    expect(await track(window).isVisible()).toBe(false);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, /);
    expect(calls).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a deferred track read cannot reopen actions or change focus after switching documents", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  const deliver = deferred();
  try {
    const prior = await activeTab(window).getAttribute("data-document");
    const duo = await answer<Page>(await responseFor(window, "open", () => window.choose("guitarDuo")));
    const document = (id: string | null) => page.locator(`[role="tab"][data-document="${id}"]`);
    const first = map(window).getByRole("button", { name: "Select track 1", exact: true });
    const second = map(window).getByRole("button", { name: "Select track 2", exact: true });
    const calls = submissions(window);
    await second.click();
    await window.settle();
    await rowActions(window, "Guitar 2");
    await page.keyboard.press("Control+Tab");
    expect(await page.locator("dialog[open]").count()).toBe(1);
    expect(await document(duo.score.session).getAttribute("aria-selected")).toBe("true");
    await page.keyboard.press("Escape");

    let held: { request: { session: string; page: PageRequest }; page: Page } | undefined;
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request.call !== "read" || request.session !== duo.score.session || held) return route.continue();
      const response = await route.fetch();
      held = { request, page: await answer<Page>(response) };
      await deliver.wait;
      await route.fulfill({ response });
    });
    await first.click();
    await expect.poll(() => held?.page.staff).toBe(duo.staff);
    expect(held?.request).toMatchObject({
      session: duo.score.session,
      page: {
        first: 1,
        count: 16,
        staff: duo.staff,
        voice: 1,
        caret: { measure: duo.stops[duo.caret]?.measure, onset: "0" },
      },
    });
    expect(held?.page.score.revision).toBe(duo.score.revision);
    expect(await secondaryClick(second)).toBe(true);
    expect(await page.locator("dialog[open]").count()).toBe(0);
    await document(prior).click();
    expect(await activeTab(window).getAttribute("data-document")).toBe(prior);
    await button(window, "Inspector").focus();
    deliver.release();
    await window.settle();
    expect(await focused(button(window, "Inspector"))).toBe(true);
    expect(await activeTab(window).getAttribute("data-document")).toBe(prior);
    expect(await map(window).getByRole("rowheader").count()).toBe(1);
    expect(await page.locator("dialog[open]").count()).toBe(0);

    await document(duo.score.session).click();
    await window.settle();
    expect(await activeTab(window).getAttribute("data-document")).toBe(duo.score.session);
    expect(await map(window).getByRole("rowheader").count()).toBe(2);
    expect(await first.getAttribute("aria-pressed")).toBe("true");
    expect(await second.getAttribute("aria-pressed")).toBe("false");
    expect(await page.locator("dialog[open]").count()).toBe(0);
    expect(calls).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    deliver.release();
    await page.close();
  }
});

async function observeMapGesture(window: Window) {
  const calls: string[] = [];
  window.page.on("request", (request) => {
    if (!request.url().endsWith("/session")) return;
    const { call } = request.postDataJSON();
    if (call === "read" || call === "submit") calls.push(call);
  });
  const root = window.page.locator("html");
  await root.evaluate((element) => {
    const events: string[][] = [];
    for (const kind of ["gotpointercapture", "lostpointercapture", "pointerup", "pointercancel"]) {
      document.addEventListener(
        kind,
        (event) => {
          const target = event.target;
          const mapBar = target instanceof HTMLElement ? target.dataset.mapBar : undefined;
          events.push([kind, mapBar ?? (target === document ? "document" : "other")]);
          if (kind === "gotpointercapture" && event instanceof PointerEvent) {
            element.setAttribute("data-test-map-pointer", String(event.pointerId));
          }
          element.setAttribute("data-test-map-events", JSON.stringify(events));
        },
        true,
      );
    }
  });
  const events = async () => JSON.parse((await root.getAttribute("data-test-map-events")) ?? "[]") as string[][];
  const cell = (bar: number) => map(window).getByRole("button", { name: `Go to track 1 bar ${bar}`, exact: true });
  const first = cell(1);
  return {
    calls,
    events,
    first,
    cell,
    async hold(bar = 1) {
      const captures = async () => (await events()).filter(([kind]) => kind === "gotpointercapture");
      const prior = (await captures()).length;
      const position = await cell(bar).boundingBox();
      if (!position || position.width <= 6) throw new Error(`Missing Guitar 1 bar ${bar}.`);
      const { x, y, width, height } = position;
      await window.page.mouse.move(x + width / 2, y + height / 2);
      await window.page.mouse.down();
      await window.page.mouse.move(x + width / 2 + 1, y + height / 2);
      await expect.poll(captures).toHaveLength(prior + 1);
      expect((await captures()).at(-1)).toEqual(["gotpointercapture", String(bar)]);
      return Number(await root.getAttribute("data-test-map-pointer"));
    },
  };
}

test("all track entrances refuse activation during a captured map gesture", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const gesture = await observeMapGesture(window);
    await gesture.hold();
    expect(await addOpener(window).isDisabled()).toBe(true);
    expect(await rowOpener(window, "Guitar 1").isDisabled()).toBe(true);
    expect(await opener(window).isDisabled(), "Inspector Track actions must be disabled during map capture").toBe(true);
    expect(await opener(window).getAttribute("aria-disabled")).toBe("true");
    await opener(window).press("Enter");
    expect(await page.locator("dialog[open]").count()).toBe(0);
    expect(await secondaryClick(map(window).getByRole("button", { name: "Select track 1", exact: true }))).toBe(true);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, /);
    expect(gesture.calls).toEqual([]);

    await page.mouse.up();
    await window.settle();
    expect(await gesture.events()).toEqual([
      ["gotpointercapture", "1"],
      ["pointerup", "1"],
      ["lostpointercapture", "1"],
    ]);
    expect(await opener(window).isEnabled()).toBe(true);
    expect(gesture.calls).toEqual([]);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, /);

    await gesture.hold();
    await gesture.cell(2).hover();
    await page.mouse.up();
    await window.settle();
    const scope = page.getByRole("status", { name: "Bar action scope", exact: true });
    expect(await scope.innerText()).toMatch(/bars 1[–-]2/);
    await sheet(window).focus();
    await window.press("Escape");
    await gesture.cell(2).click({ modifiers: ["Shift"] });
    await window.settle();
    expect(await scope.innerText()).toMatch(/bars 1[–-]2/);
    await sheet(window).focus();
    await window.press("Escape");

    const nextBar = gesture.cell(2);
    const pointer = await gesture.hold(2);
    await nextBar.evaluate((element, pointer) => element.releasePointerCapture(pointer), pointer);
    await page.mouse.up();
    await window.settle();
    expect((await gesture.events()).slice(-2)).toEqual([
      ["lostpointercapture", "2"],
      ["pointerup", "2"],
    ]);
    expect(await window.text(), "Canceling capture must leave the caret on its former bar").toMatch(/^Bar 1, beat 1, /);
    await nextBar.click();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 2, beat 1, /);
    expect(gesture.calls).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.mouse.up().catch(() => {});
    await page.close();
  }
});

test("replacing the captured map window retires its gesture before the next track action", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const gesture = await observeMapGesture(window);
    await gesture.hold();
    const next = globalView(window).getByRole("button", { name: "Next window", exact: true });
    await next.press("Enter");
    await gesture.first.waitFor({ state: "detached" });
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 17, beat 1, /);
    await page.mouse.move(890, 450);
    await page.mouse.up();
    await window.settle();
    expect(await gesture.events()).toEqual([
      ["gotpointercapture", "1"],
      ["lostpointercapture", "document"],
      ["pointerup", "other"],
    ]);
    expect(gesture.calls).toEqual(["read"]);
    expect(await window.text()).toMatch(/^Bar 17, beat 1, /);
    expect(await page.locator("dialog[open]").count()).toBe(0);
    expect(
      await addOpener(window).isEnabled(),
      "Global View Add must recover when the captured map window is replaced",
    ).toBe(true);

    for (const control of [addOpener(window), rowOpener(window, "Guitar 1"), opener(window)]) {
      expect(await control.isEnabled()).toBe(true);
      await control.press("Enter");
      const dialog = page.locator("dialog[open]");
      await dialog.waitFor();
      await page.keyboard.press("Escape");
      await dialog.waitFor({ state: "detached" });
      expect(await focused(control)).toBe(true);
    }
    expect(gesture.calls).toEqual(["read"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.mouse.up().catch(() => {});
    await page.close();
  }
});

test("track actions return focus after native close retains the dialog input", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page } = window;
  const restoreClose = await page.evaluateHandle(() => {
    const originalClose = HTMLDialogElement.prototype.close;
    HTMLDialogElement.prototype.close = function (value?: string) {
      // Model WebKit retaining the closing dialog's focus right up to removal.
      if (!this.matches(".track-actions-dialog")) originalClose.call(this, value);
    };
    return () => {
      HTMLDialogElement.prototype.close = originalClose;
    };
  });
  try {
    await window.choose("guitarDuo");
    await window.goTo(17);
    const calls = submissions(window);
    await addOpener(window).click();
    expect(await focused(menu(window).getByRole("combobox", { name: "Guitar preset", exact: true }))).toBe(true);
    await page.keyboard.press("Escape");
    await menu(window).waitFor({ state: "detached" });
    expect(await focused(addOpener(window)), "Restore the Add guitar opener after the focused dialog unmounts").toBe(
      true,
    );

    const row = await rowActions(window, "Guitar 1");
    await row.getByRole("button", { name: "Delete track", exact: true }).click();
    const confirm = confirmation(window);
    await confirm.getByRole("button", { name: "Cancel", exact: true }).click();
    await confirm.waitFor({ state: "detached" });
    expect(await focused(rowOpener(window, "Guitar 1"))).toBe(true);

    await actions(window);
    await page.keyboard.press("Escape");
    await menu(window).waitFor({ state: "detached" });
    expect(await focused(opener(window))).toBe(true);
    expect(await window.text()).toMatch(/^Bar 17, beat 1, /);
    expect(calls).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await restoreClose.evaluate((restore) => restore());
    await restoreClose.dispose();
    await page.close();
  }
});

function trackMouseSequence(control: Locator, gesture: "secondary" | "following") {
  return control.evaluate((element, gesture) => {
    const box = element.getBoundingClientRect();
    const clientX = box.x + box.width / 2;
    const clientY = box.y + box.height / 2;
    const hit = document.elementFromPoint(clientX, clientY);
    if (!hit || !element.contains(hit)) throw new Error("The track label must be hit at the recorded coordinates.");
    const common = { bubbles: true, cancelable: true, clientX, clientY, detail: 1 };
    if (gesture === "following") {
      hit.dispatchEvent(new MouseEvent("mousedown", { ...common, button: 0, buttons: 3 }));
      hit.dispatchEvent(new MouseEvent("mouseup", { ...common, button: 0, buttons: 2 }));
      hit.dispatchEvent(new MouseEvent("click", { ...common, button: 0, buttons: 2 }));
      return true;
    }
    const secondary = { ...common, button: 2, buttons: 2 };
    hit.dispatchEvent(new PointerEvent("pointerdown", { ...secondary, pointerType: "mouse", isPrimary: true }));
    hit.dispatchEvent(new MouseEvent("mousedown", secondary));
    const preserved = hit.dispatchEvent(new MouseEvent("contextmenu", { ...secondary, detail: 0 }));
    hit.dispatchEvent(new MouseEvent("mouseup", { ...common, button: 0, buttons: 2 }));
    hit.dispatchEvent(new MouseEvent("click", { ...common, button: 0, buttons: 2 }));
    return preserved;
  }, gesture);
}

test("an inactive track ignores the compatibility click from a secondary press", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page } = window;
  try {
    const original = await answer<Page>(await responseFor(window, "open", () => window.choose("guitarDuo")));
    const first = map(window).getByRole("button", { name: "Select track 1", exact: true });
    const second = map(window).getByRole("button", { name: "Select track 2", exact: true });
    const before = await window.text();
    const calls: string[] = [];
    page.on("request", (request) => {
      if (!request.url().endsWith("/session")) return;
      const { call } = request.postDataJSON();
      if (call === "read" || call === "submit") calls.push(call);
    });

    expect(await trackMouseSequence(second, "secondary")).toBe(true);
    await window.settle();
    expect(await first.getAttribute("aria-pressed"), "Inactive secondary click must keep Guitar 1 active").toBe("true");
    expect(await second.getAttribute("aria-pressed")).toBe("false");
    expect(await activeTab(window).getAttribute("data-document")).toBe(original.score.session);
    expect(await window.text()).toBe(before);
    expect(await page.locator("dialog[open]").count()).toBe(0);
    expect(calls).toEqual([]);

    // A native context gesture may also end without a compatibility click.
    await second.click({ button: "right" });
    await window.settle();
    expect(await first.getAttribute("aria-pressed")).toBe("true");
    expect(calls).toEqual([]);

    const selected = await answer<Page>(
      await responseFor(window, "read", () => trackMouseSequence(second, "following")),
    );
    await window.settle();
    expect(selected.staff).toBe(original.score.parts[1]?.staves[0]?.staff);
    expect(await second.getAttribute("aria-pressed")).toBe("true");
    expect(calls).toEqual(["read"]);

    await first.click({ button: "right" });
    await window.settle();
    expect(await second.getAttribute("aria-pressed")).toBe("true");
    expect(await page.locator("dialog[open]").count()).toBe(0);
    expect(calls).toEqual(["read"]);
    await responseFor(window, "read", () => first.click());
    await window.settle();
    expect(await first.getAttribute("aria-pressed")).toBe("true");
    expect(calls).toEqual(["read", "read"]);

    await second.click({ button: "right" });
    await window.settle();
    expect(await first.getAttribute("aria-pressed")).toBe("true");
    expect(calls).toEqual(["read", "read"]);
    await responseFor(window, "read", () => second.press("Enter"));
    await window.settle();
    expect(await second.getAttribute("aria-pressed")).toBe("true");
    await second.click({ button: "right" });
    await rowMenu(window, "Guitar 2").waitFor();
    await page.keyboard.press("Escape");
    expect(await focused(rowOpener(window, "Guitar 2"))).toBe(true);
    expect(calls).toEqual(["read", "read", "read"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test.each(["focus", "dialog"] as const)(
  "track cancellation yields to competing %s during removal",
  async (competing) => {
    const window = await desk.open({ width: 1668, height: 1014 });
    const { page } = window;
    const restoreClose = await page.evaluateHandle((competing) => {
      const originalClose = HTMLDialogElement.prototype.close;
      const modal = document.createElement("dialog");
      modal.setAttribute("aria-label", "Newer command");
      const action = document.createElement("button");
      action.textContent = "Continue";
      modal.append(action);
      HTMLDialogElement.prototype.close = function (value?: string) {
        originalClose.call(this, value);
        if (!this.matches(".track-actions-dialog") || this.hasAttribute("data-test-closed")) return;
        this.setAttribute("data-test-closed", "");
        if (competing === "dialog") {
          document.body.append(modal);
          modal.showModal();
          action.focus();
          return;
        }
        const target = document.getElementById("toggle-inspector");
        target?.focus({ preventScroll: true });
        if (target === document.activeElement) document.body.setAttribute("data-test-competition", "focused");
        target?.blur();
      };
      return () => {
        HTMLDialogElement.prototype.close = originalClose;
        if (modal.open) modal.close();
        modal.remove();
        document.body.removeAttribute("data-test-competition");
      };
    }, competing);
    try {
      await window.choose("guitarDuo");
      const calls = submissions(window);
      await addOpener(window).press("Enter");
      await menu(window).waitFor();
      await page.keyboard.press("Escape");
      await menu(window).waitFor({ state: "detached" });
      if (competing === "dialog") {
        const newer = page.getByRole("dialog", { name: "Newer command", exact: true });
        await newer.waitFor();
        expect(await focused(newer.getByRole("button", { name: "Continue", exact: true }))).toBe(true);
      } else {
        expect(await page.locator("body").getAttribute("data-test-competition")).toBe("focused");
        expect(await focused(page.locator("body"))).toBe(true);
      }
      expect(
        await page
          .locator(".overview-heading .track-actions-opener")
          .evaluate((element) => element === document.activeElement),
      ).toBe(false);
      expect(calls).toEqual([]);
      expect(window.complaints).toEqual([]);
    } finally {
      await restoreClose.evaluate((restore) => restore());
      await restoreClose.dispose();
      await page.close();
    }
  },
);
