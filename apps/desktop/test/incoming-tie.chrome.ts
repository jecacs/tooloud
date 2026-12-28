import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type {
  ImportAccepted,
  ImportStatus,
  Intent,
  Page,
  PageRequest,
  ProjectResult,
  Submitted,
} from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";
import { incomingTieMusicXml } from "./voice-passage.fixture.ts";

const removal = "Remove tie from previous note";
const wide = { width: 1440, height: 1000 };
const compact = { width: 840, height: 940 };
const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const barNumbers = (page: Page) => page.score.measures.map(({ number }) => number);
const rightBars = Array.from({ length: 16 }, (_, index) => index + 17);
const step = { base: "quarter", dots: 0, tuplet: null } as const;

async function result<T>(response: { json(): Promise<unknown> }): Promise<T> {
  const reply = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in reply) throw new Error(reply.error.message);
  return reply.ok;
}

async function action<T>(window: Window, call: string, activate: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (!["/session", "/session/import"].includes(new URL(response.url()).pathname)) return false;
      const request = response.request().postDataJSON();
      return request?.call === call && (action === undefined || request.action === action);
    }),
    activate(),
  ]);
  const data = await result<T>(response);
  await window.settle();
  return { data, request: response.request() };
}

async function install(window: Window) {
  const { page } = window;
  const name = "incoming-tie-exercise.musicxml";
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
  const reviewing = page.waitForResponse(async (response) => {
    return (
      new URL(response.url()).pathname === "/session/import" &&
      response.request().postDataJSON()?.call === "importStatus" &&
      (await result<ImportStatus>(response)).state === "review"
    );
  });
  const [review] = await Promise.all([
    reviewing,
    chooser.setFiles({ name, mimeType: "application/xml", buffer: incomingTieMusicXml() }),
  ]);
  expect(await result<ImportStatus>(review)).toMatchObject({
    state: "review",
    report: { editable: true, fatal: 0, losses: 0, diagnostics: [] },
  });
  const accepted = await action<ImportAccepted>(window, "importAccept", () =>
    button(window, "Open imported score").click(),
  );
  if (!accepted.data.page) throw new Error("Missing the approved exercise.");
  return accepted;
}

async function access(window: Window, request: { headerValue(name: string): Promise<string | null> }) {
  const client = await request.headerValue("x-client");
  if (!client) throw new Error("Missing the mounted session's preview client.");
  return async <T>(data: Record<string, unknown>) =>
    result<T>(
      await window.page.request.post(new URL("/session", window.page.url()).href, {
        headers: { "x-client": client },
        data,
      }),
    );
}

function voice(page: Page, bar: number, number: number) {
  const measure = page.score.measures.find((measure) => measure.number === bar);
  const own = page.score.parts[0]?.staves[0]?.bars
    .find((staffBar) => staffBar.measure === measure?.measure)
    ?.voices.find((voice) => voice.voice === number);
  if (!own) throw new Error(`Missing voice ${number} of bar ${bar}.`);
  return own;
}

function tones(page: Page, bar: number, onset: string) {
  const cell = voice(page, bar, 4).cells.find((cell) => cell.onset === onset);
  if (cell?.kind !== "notes") throw new Error(`Missing notes at ${bar}.${onset}.`);
  return cell.notes;
}

function tone(page: Page, bar: number, onset: string) {
  const found = tones(page, bar, onset).find((note) => note.stop?.string === 2);
  if (!found) throw new Error(`Missing the second string at ${bar}.${onset}.`);
  return found;
}

async function selectVoiceFour(window: Window) {
  await action<Page>(window, "read", () => button(window, "Voice 4").press("Space"));
  await expect.poll(() => button(window, "Voice 4").getAttribute("aria-current")).toBe("true");
}

async function rightWindow(window: Window) {
  const end = await action<Page>(window, "read", () => window.goTo(32));
  expect(barNumbers(end.data)).toEqual(rightBars);
  await window.goTo(17);
  expect(await window.text()).toMatch(/^Bar 17, beat 1,/);
  expect(await button(window, "Earlier bars").count()).toBe(1);
  expect(await button(window, "Later bars").count()).toBe(0);
  // Two upper-voice attacks per bar, plus B and C. Bar 16 would contribute its separate chord.
  await expect.poll(async () => (await window.frets()).length).toBe(34);
  await expect.poll(async () => (await window.heads()).length).toBe(34);
  return end.data;
}

async function clickTab(window: Window) {
  const [caret] = await window.marks("caret");
  if (!caret) throw new Error("Missing the selected beat.");
  const fret = (await window.frets())
    .filter(({ x, y }) => Math.abs(x - caret.x) < 12 && Math.abs(y - caret.y) < 45)
    .sort((a, b) => b.y - a.y)[0];
  await window.click(fret);
}

async function linkedSelection(window: Window, beat: 1 | 2, view: "tab" | "staff") {
  expect(await window.text()).toBe(
    `Bar 17, beat ${beat}, ${view === "tab" ? "string 2" : "at B4"}: B4, sounds B3, string 2 fret 0, quarter`,
  );
  await expect.poll(async () => (await window.marks("selection")).length).toBe(2);
  expect(await window.isInSight("caret")).toBe(true);
}

async function arcCount(window: Window, count: number) {
  for (const view of ["staff", "tab"]) {
    const arcs = window.page.locator(`.drawing path[data-tie="${view}"]:visible`);
    await expect.poll(() => arcs.count()).toBe(count);
    expect(
      await arcs.evaluateAll((paths) => paths.every((path) => (path as SVGPathElement).getTotalLength() > 0)),
    ).toBe(true);
  }
}

async function capture(window: Window, name: string) {
  const directory = process.env.TOO_LOUD_TIE_CAPTURES;
  if (directory) await window.page.screenshot({ path: join(directory, name) });
}

test("removes the incoming half of a Voice 4 chain on bars 17–32 and reopens the saved result", async ({
  onTestFinished,
}) => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-incoming-tie-"));
  const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  let desk: Desk | undefined;
  onTestFinished(async () => {
    try {
      await desk?.end();
    } finally {
      if (priorLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
      else process.env.TOO_LOUD_PREVIEW_LIBRARY = priorLibrary;
      await rm(library, { recursive: true, force: true });
    }
  });
  desk = await Desk.start();
  const window = await desk.open(wide);
  const imported = await install(window);
  const ask = await access(window, imported.request);
  const score = imported.data.page;
  if (!score) throw new Error("Missing the imported score.");
  expect(score.score.measureCount).toBe(32);
  expect(score.constantQuarterTempo).toBe("120");
  await selectVoiceFour(window);

  const inspect = (session: string, first: number) =>
    ask<Page>({
      call: "read",
      session,
      page: { first, count: 16, staff: score.staff, voice: 4, step, caret: null } satisfies PageRequest,
    });
  const original = await inspect(score.score.session, 16);
  const a = tone(original, 16, "3");
  const b = tone(original, 17, "0");
  const c = tone(original, 17, "1");
  const chord = tones(original, 16, "3");
  expect(chord.map(({ midi, stop }) => [midi, stop?.string])).toEqual([
    [59, 2],
    [55, 3],
  ]);
  expect(a.tieTo).toBe(b.note);
  expect(b).toMatchObject({ tieFrom: a.note, tieCandidate: c.note });

  await window.goTo(16);
  await window.press("ArrowRight", "ArrowRight", "ArrowRight");
  // Select A over the other chord tones by its TAB height.
  const [headCaret] = await window.marks("caret");
  if (!headCaret) throw new Error("Missing bar 16 caret.");
  const atChord = (await window.frets())
    .filter(({ x, y }) => Math.abs(x - headCaret.x) < 12 && Math.abs(y - headCaret.y) < 45)
    .sort((first, second) => first.y - second.y);
  await window.click(atChord[1]);
  expect(await window.text()).toMatch(/^Bar 16, beat 4, string 2:/);
  expect(await button(window, "Tie").getAttribute("aria-pressed")).toBe("true");
  expect(await button(window, removal).isDisabled()).toBe(true);

  await rightWindow(window);
  await clickTab(window);
  await linkedSelection(window, 1, "tab");
  const add = { do: "setTie", from: b.note, to: c.note, enabled: true };
  const joined = await action<Submitted>(window, "submit", () => window.press("t"));
  expect((joined.request.postDataJSON().intent as Intent).action).toEqual({ do: "edit", edits: [add] });
  expect(joined.data.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
  const chain = joined.data.page;
  expect(barNumbers(chain)).toEqual(rightBars);
  expect(tone(chain, 17, "0")).toMatchObject({ note: b.note, tieFrom: a.note, tieTo: c.note });
  expect(tone(chain, 17, "1").tieFrom).toBe(b.note);
  await arcCount(window, 2);

  const checkPreview = async (target: Page, quarterFrames: readonly [number, number][]) => {
    for (const rate of [44_100, 48_000]) {
      const { session, revision } = target.score;
      const plan = await ask<Preview>({ call: "preview", session, revision, rate });
      expect(plan).toMatchObject({ session, revision, rate });
      expect(plan.holds.filter(({ key }) => key === 59).map(({ start, end }) => [start, end])).toEqual(
        quarterFrames.map(([start, end]) => [(start * rate) / 2, (end * rate) / 2]),
      );
      expect(plan.holds.filter(({ key }) => key === 55).map(({ start, end }) => [start, end])).toEqual([
        [(63 * rate) / 2, 32 * rate],
      ]);
      expect(plan.holds.filter(({ key }) => key === 64)).toHaveLength(64);
    }
  };
  await checkPreview(chain, [[63, 66]]);

  const outgoingRemoved = await action<Submitted>(window, "submit", () => window.press("t"));
  expect((outgoingRemoved.request.postDataJSON().intent as Intent).action).toEqual({
    do: "edit",
    edits: [{ ...add, enabled: false }],
  });
  expect(tone(outgoingRemoved.data.page, 17, "0")).toMatchObject({ note: b.note, tieFrom: a.note });
  expect(tone(outgoingRemoved.data.page, 17, "0").tieTo).toBeUndefined();
  const restored = await window.change(window.shortcuts.undo);
  expect(barNumbers(restored.page)).toEqual(rightBars);
  expect(restored.page.score.parts).toEqual(chain.score.parts);

  const staffMark = (await window.marks("selection")).sort((first, second) => first.y - second.y)[0];
  await window.click(staffMark);
  await linkedSelection(window, 1, "staff");
  const tool = button(window, removal);
  await expect.poll(() => tool.isEnabled()).toBe(true);
  expect(await tool.getAttribute("title")).toBe(removal);
  expect(await tool.getAttribute("aria-pressed")).toBeNull();
  expect(await button(window, "Tie").getAttribute("aria-pressed")).toBe("true");
  await capture(window, "incoming-tie-ordinary-1440.png");

  await window.page.setViewportSize(compact);
  await window.settle();
  const palette = window.page.getByRole("complementary", { name: "Editing palette" });
  if (!(await palette.isVisible())) await window.press("F2");
  await expect.poll(() => tool.isEnabled()).toBe(true);
  await linkedSelection(window, 1, "staff");
  expect(await tool.isVisible()).toBe(true);
  expect(await window.frets()).toHaveLength(34);
  await capture(window, "incoming-tie-compact-840.png");

  // Tab reaches the one-shot tool after the last enabled rhythm control.
  await button(window, "Tie").focus();
  await window.press("Tab");
  expect(await tool.evaluate((element) => element === document.activeElement)).toBe(true);
  const split = await action<Submitted>(window, "submit", () => window.press("Space"));
  const { intent, page: requested } = split.request.postDataJSON() as { intent: Intent; page: PageRequest };
  expect(intent).toEqual({
    session: chain.score.session,
    expected: restored.page.score.revision,
    operation: expect.stringMatching(/^[0-9a-f]{32}$/u),
    action: { do: "edit", edits: [{ do: "setTie", from: a.note, to: b.note, enabled: false }] },
  });
  expect(requested).toMatchObject({ first: 17, count: 16, staff: chain.staff, voice: 4 });
  expect(split.data.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
  expect(barNumbers(split.data.page)).toEqual(rightBars);
  expect(await window.hasFocus()).toBe(true);
  await linkedSelection(window, 1, "staff");
  await arcCount(window, 1);
  expect(await tool.isDisabled()).toBe(true);
  expect(await button(window, "Tie").getAttribute("aria-pressed")).toBe("true");
  const after = await inspect(score.score.session, 16);
  expect(tone(after, 16, "3")).toMatchObject({ note: a.note, tieCandidate: b.note });
  expect(tone(after, 16, "3").tieTo).toBeUndefined();
  expect(tone(after, 17, "0")).toMatchObject({ note: b.note, tieTo: c.note });
  expect(tone(after, 17, "0").tieFrom).toBeUndefined();
  expect(tone(after, 17, "1").tieFrom).toBe(b.note);
  expect(tones(after, 16, "3")[1]).toEqual(chord[1]);
  for (const bar of [16, 17]) expect(voice(after, bar, 1)).toEqual(voice(original, bar, 1));
  await checkPreview(split.data.page, [
    [63, 64],
    [64, 66],
  ]);
  await capture(window, "incoming-tie-split-840.png");

  const undone = await window.change(window.shortcuts.undo);
  expect(undone.page.score.parts).toEqual(chain.score.parts);
  expect(undone.page.canRedo).toBe(true);
  await checkPreview(undone.page, [[63, 66]]);
  const redone = await window.change(window.shortcuts.redo);
  expect(redone.page.score.parts).toEqual(split.data.page.score.parts);
  expect(redone.page.canRedo).toBe(false);
  await checkPreview(redone.page, [
    [63, 64],
    [64, 66],
  ]);

  await window.press("ArrowRight");
  const tabMark = (await window.marks("selection")).sort((first, second) => first.y - second.y).at(-1);
  await window.click(tabMark);
  await linkedSelection(window, 2, "tab");
  await expect.poll(() => tool.isEnabled()).toBe(true);
  expect(await button(window, "Tie").isDisabled()).toBe(true);
  const attempts: Intent[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit")
      attempts.push(request.postDataJSON().intent as Intent);
  });
  await window.press("t");
  expect(attempts).toEqual([]);
  const tail = await action<Submitted>(window, "submit", () => tool.press("Enter"));
  expect((tail.request.postDataJSON().intent as Intent).action).toEqual({
    do: "edit",
    edits: [{ ...add, enabled: false }],
  });
  expect(tone(tail.data.page, 17, "1").tieFrom).toBeUndefined();
  await linkedSelection(window, 2, "tab");
  expect(await window.hasFocus()).toBe(true);
  await arcCount(window, 0);
  await window.change(window.shortcuts.undo);

  const saved = await action<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
  if (saved.data.kind !== "saved") throw new Error("Missing the saved exercise.");
  const project = saved.data.project;
  expect(project.dirty).toBe(false);
  await button(window, `Project library, Project ${project.id} · Saved`).click();
  await action<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");
  expect(window.complaints).toEqual([]);
  await window.page.close();
  await desk.end();
  desk = await Desk.start();

  const fresh = await desk.open(wide);
  await button(fresh, /^Project library,/).click();
  const opened = await action<ProjectResult>(
    fresh,
    "project",
    () => button(fresh, `Open Project ${project.id}`).click(),
    "open",
  );
  if (opened.data.kind !== "opened") throw new Error("Missing the reopened exercise.");
  expect(opened.data.page.score.session).not.toBe(score.score.session);
  expect(opened.data.page).toMatchObject({ project, canUndo: false, canRedo: false });
  await selectVoiceFour(fresh);
  const persisted = await rightWindow(fresh);
  const newB = tone(persisted, 17, "0");
  const newC = tone(persisted, 17, "1");
  expect(newB.tieFrom).toBeUndefined();
  expect(newB.tieTo).toBe(newC.note);
  expect(newC.tieFrom).toBe(newB.note);
  await clickTab(fresh);
  await linkedSelection(fresh, 1, "tab");
  await arcCount(fresh, 1);
  expect(await button(fresh, removal).isDisabled()).toBe(true);
  const reopened = await access(fresh, opened.request);
  const next = await reopened<Page>({
    call: "read",
    session: persisted.score.session,
    page: { first: 16, count: 16, staff: persisted.staff, voice: 4, step, caret: null } satisfies PageRequest,
  });
  expect(tones(next, 16, "3").map(({ midi, stop, tieTo }) => [midi, stop?.string, tieTo])).toEqual([
    [59, 2, undefined],
    [55, 3, undefined],
  ]);
  await button(fresh, `Project library, Project ${project.id} · Saved`).click();
  await action<ProjectResult>(fresh, "project", () => button(fresh, "Close project…").click(), "closeProject");
  expect(fresh.complaints).toEqual([]);
});
