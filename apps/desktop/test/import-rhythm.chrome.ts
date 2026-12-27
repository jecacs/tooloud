import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportAccepted, Page, ProjectResult } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-import-rhythm-"));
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

// Extend the repository-owned synthetic open-E exercise without changing its guitar setup.
const guitar = new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url);
const filename = "written-rhythm.musicxml";
const triplet = "<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>";
const written = (ticks: number, base: string, marks = "") =>
  `<duration>${ticks}</duration><type>${base}</type>${marks}`;
const rest = (ticks: number, base: string) => `<note><rest/>${written(ticks, base)}</note>`;
function note(fret: number, pitch: string, duration: string) {
  return `<note><pitch>${pitch}<octave>5</octave></pitch>${duration}<notations><technical><string>1</string><fret>${fret}</fret></technical></notations></note>`;
}

async function source() {
  const seed = await readFile(guitar, "utf8");
  const [head] = seed.split('    <measure number="1">');
  const setup = seed
    .match(/<attributes>[\s\S]*?<\/attributes>/)?.[0]
    .replace("<divisions>1</divisions>", "<divisions>96</divisions>");
  if (!setup) throw new Error("Missing the guitar fixture setup.");
  const ordinary = rest(384, "whole");
  const end = [
    rest(96, "quarter").repeat(3) +
      note(2, "<step>F</step><alter>1</alter>", written(32, "eighth", triplet)) +
      note(4, "<step>G</step><alter>1</alter>", written(32, "eighth", triplet)) +
      note(5, "<step>A</step>", written(32, "eighth", triplet)),
    note(0, "<step>E</step>", written(96, "quarter")) +
      note(7, "<step>B</step>", written(84, "eighth", "<dot/><dot/>")) +
      rest(6, "64th") +
      note(8, "<step>C</step>", written(3, "128th")).replace("<octave>5", "<octave>6") +
      rest(3, "128th") +
      rest(96, "quarter").repeat(2),
  ];
  const bars = Array.from(
    { length: 17 },
    (_, index) => `<measure number="${index + 1}">${index === 0 ? setup : ""}${end[index - 15] ?? ordinary}</measure>`,
  );
  return Buffer.from(`${head}${bars.join("")}</part></score-partwise>`);
}

async function answer<T>(response: Response): Promise<T> {
  const payload = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in payload) throw new Error(payload.error.message);
  return payload.ok;
}

async function project(window: Window, action: string, run: () => Promise<unknown>) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      const request = response.request().postDataJSON();
      return (
        new URL(response.url()).pathname === "/session" && request?.call === "project" && request.action === action
      );
    }),
    run(),
  ]);
  const result = await answer<ProjectResult>(response);
  await window.settle();
  return result;
}

const cells = (page: Page, index: number) =>
  (page.score.parts[0]?.staves[0]?.bars[index]?.voices[0]?.cells ?? []).filter(({ kind }) => kind !== "space");
const passage = (page: Page, index: number) =>
  cells(page, index).map(({ kind, onset, value, ...cell }) => ({
    kind,
    onset,
    value,
    stops: "notes" in cell ? cell.notes.map(({ stop }) => stop) : [],
  }));
const value = (base: string, dots = 0, tuplet: { actual: number; normal: number } | null = null) => ({
  base,
  dots,
  tuplet,
});
const expectedTriplets = [2, 4, 5].map((fret, index) => ({
  kind: "notes",
  onset: ["3", "10/3", "11/3"][index],
  value: value("eighth", 0, { actual: 3, normal: 2 }),
  stops: [{ string: 1, fret }],
}));
const expectedShort = [
  ["notes", "0", "quarter", 0, 0],
  ["notes", "1", "eighth", 2, 7],
  ["rest", "15/8", "sixtyFourth", 0, null],
  ["notes", "31/16", "hundredTwentyEighth", 0, 8],
  ["rest", "63/32", "hundredTwentyEighth", 0, null],
  ["rest", "2", "quarter", 0, null],
  ["rest", "3", "quarter", 0, null],
].map(([kind, onset, base, dots, fret]) => ({
  kind,
  onset,
  value: value(String(base), Number(dots)),
  stops: fret === null ? [] : [{ string: 1, fret }],
}));

test("reviews and opens an exact written rhythm across the score window, then edits and reopens it", async () => {
  const window = await desk.open({ width: 1440, height: 1000 });
  const { page, shortcuts } = window;
  const button = (name: string | RegExp) => page.getByRole("button", { name, exact: true });
  const review = page.getByRole("region", { name: "Review score import" });
  const accept = review.getByRole("button", { name: "Open imported score", exact: true });
  const tabs = page.getByRole("tablist", { name: "Open scores", exact: true });
  const payload = await source();
  const choose = async () => {
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button("Import score…").click()]);
    await chooser.setFiles({ name: filename, mimeType: "application/xml", buffer: payload });
    await review.getByText(filename, { exact: true }).waitFor();
    await window.settle();
  };
  const tab = (id: string) => tabs.locator(`[data-document="${id}"]`);
  try {
    const original = (await window.change("9")).page;
    await choose();
    expect(await tabs.getByRole("tab").count()).toBe(1);
    await review.getByRole("button", { name: "Decline", exact: true }).click();
    await window.settle();
    expect(await tab(original.score.session).getAttribute("aria-selected")).toBe("true");
    expect(await window.text()).toContain("fret 9");

    await choose();
    expect(await accept.count(), (await review.innerText()).trim()).toBe(1);
    const [approval] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session/import" &&
          response.request().postDataJSON()?.call === "importAccept",
      ),
      accept.click(),
    ]);
    const accepted = await answer<ImportAccepted>(approval);
    if (!accepted.page) throw new Error("Missing the opened score.");
    const initial = accepted.page;
    await window.settle();
    expect(initial.score.session).not.toBe(original.score.session);
    expect(initial.canUndo).toBe(false);
    expect(initial.canRedo).toBe(false);
    expect(await tab(initial.score.session).getAttribute("aria-selected")).toBe("true");
    expect(await tabs.getByRole("tab").count()).toBe(2);

    await window.goTo(16);
    const lastTriplet = (await window.frets()).find(({ text }) => text === "5");
    expect(await window.headOf("5")).toBeDefined();
    await window.click(lastTriplet);
    const anchor = await window.text();
    expect(anchor).toMatch(/^Bar 16, beat 4 2\/3, string 1:/);
    await window.press("Shift+ArrowRight");
    expect(await page.getByRole("status", { name: "Beat selection scope", exact: true }).innerText()).toContain("17.1");
    expect(await page.locator('.beat-selection[data-view="staff"]').count()).toBeGreaterThan(0);
    expect(await page.locator('.beat-selection[data-view="tab"]').count()).toBeGreaterThan(0);
    await window.press("Escape");
    const short = (await window.frets()).find(({ text }) => text === "8");
    const shortHead = await window.headOf("8");
    expect(short).toBeDefined();
    await window.click(shortHead);
    expect(await window.text()).toBe("Bar 17, beat 2 15/16, at C6: C6, sounds C5, string 1 fret 8, 128th");
    await window.click(short);
    expect(await window.text()).toMatch(/^Bar 17, beat 2 15\/16, string 1:.*fret 8/);

    const edited = await window.change("3");
    expect(edited.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(edited.page.score.revision).toBe("1");
    const first = edited.page.score.measures.findIndex(({ number }) => number === 16);
    expect(first).toBeGreaterThanOrEqual(0);
    expect(passage(edited.page, first).slice(-3)).toEqual(expectedTriplets);
    const changed = expectedShort.map((cell, index) =>
      index === 3 ? { ...cell, stops: [{ string: 1, fret: 3 }] } : cell,
    );
    expect(passage(edited.page, first + 1)).toEqual(changed);
    const undone = await window.change(shortcuts.undo);
    expect(passage(undone.page, first + 1)).toEqual(expectedShort);
    expect(undone.page.canUndo).toBe(false);
    const redone = await window.change(shortcuts.redo);
    expect(passage(redone.page, first + 1)).toEqual(changed);
    expect(redone.page.canRedo).toBe(false);
    expect(await window.headOf("3")).toBeDefined();

    const saved = await project(window, "save", () => button("Save project").click());
    if (saved.kind !== "saved") throw new Error("Missing the stored rhythm project.");
    await button(/^Project library, Project \d+ · Saved$/).click();
    expect(await project(window, "closeProject", () => button("Close project…").click())).toEqual({
      kind: "closed",
      session: initial.score.session,
    });
    expect(await tab(original.score.session).getAttribute("aria-selected")).toBe("true");
    expect(await window.text()).toContain("fret 9");
    expect(await button("Undo").isEnabled()).toBe(true);

    const reopened = await desk.open();
    try {
      await reopened.page.getByRole("button", { name: /^Project library,/ }).click();
      const reopenedScore = await project(reopened, "open", () =>
        reopened.page.getByRole("button", { name: `Open Project ${saved.project.id}`, exact: true }).click(),
      );
      if (reopenedScore.kind !== "opened") throw new Error("The rhythm project did not reopen.");
      expect(reopenedScore.page.score.session).not.toBe(initial.score.session);
      expect(reopenedScore.page.canUndo).toBe(false);
      expect(reopenedScore.page.canRedo).toBe(false);
      const [transport] = await Promise.all([
        reopened.page.waitForResponse((response) => {
          const request = response.request().postDataJSON();
          return new URL(response.url()).pathname === "/session" && request?.call === "read";
        }),
        reopened.goTo(17),
      ]);
      expect(await reopened.headOf("3")).toBeDefined();
      const stored = await answer<Page>(transport);
      const shortBar = stored.score.measures.findIndex(({ number }) => number === 17);
      expect(shortBar).toBeGreaterThan(0);
      expect(passage(stored, shortBar - 1).slice(-3)).toEqual(expectedTriplets);
      expect(passage(stored, shortBar)).toEqual(changed);
      expect(reopened.complaints).toEqual([]);
    } finally {
      await reopened.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

async function shortestSource(): Promise<Buffer> {
  const seed = await readFile(guitar, "utf8");
  const [head] = seed.split('    <measure number="1">');
  const setup = seed
    .match(/<attributes>[\s\S]*?<\/attributes>/)?.[0]
    .replace("<divisions>1</divisions>", "<divisions>384</divisions>");
  if (!setup) throw new Error("Missing the guitar fixture setup.");
  const dotted = written(21, "128th", "<dot/><dot/>");
  const inTriplet = written(14, "128th", `<dot/><dot/>${triplet}`);
  const tail = `<note><rest/>${written(288, "eighth", "<dot/>")}</note>${rest(384, "quarter").repeat(3)}`;
  const ordinary =
    note(2, "<step>F</step><alter>1</alter>", dotted) +
    `<note><rest/>${dotted}</note>` +
    note(4, "<step>G</step><alter>1</alter>", dotted) +
    `<note><rest/>${dotted}</note>` +
    rest(12, "128th");
  const triplets =
    note(5, "<step>A</step>", inTriplet) +
    `<note><rest/>${inTriplet}</note>` +
    note(7, "<step>B</step>", inTriplet) +
    `<note><rest/>${written(18, "128th", "<dot/>")}</note>` +
    rest(12, "128th") +
    rest(24, "64th");
  return Buffer.from(
    `${head}<measure number="1">${setup}${ordinary}${tail}</measure><measure number="2">${triplets}${tail}</measure></part></score-partwise>`,
  );
}

async function selectLinked(window: Window, fret: string, position: string) {
  const head = await window.headOf(fret);
  const tab = (await window.frets()).find(({ text }) => text === fret);
  if (!head || !tab) throw new Error(`Missing linked ink for fret ${fret} at ${position}.`);
  await window.click(head);
  const staffSelection = await window.text();
  expect(staffSelection.startsWith(`${position}, at `)).toBe(true);
  expect(staffSelection).toContain(`string 1 fret ${fret}`);
  await window.click(tab);
  const tabSelection = await window.text();
  expect(tabSelection.startsWith(`${position}, string 1:`)).toBe(true);
  expect(tabSelection).toContain(`fret ${fret}`);
}

test("opens double-dotted 128ths, edits the following ink and reopens both linked positions", async () => {
  const window = await desk.open({ width: 1440, height: 1000 });
  const { page, shortcuts } = window;
  const button = (name: string | RegExp) => page.getByRole("button", { name, exact: true });
  const review = page.getByRole("region", { name: "Review score import" });
  const approve = review.getByRole("button", { name: "Open imported score", exact: true });
  const tabs = page.getByRole("tablist", { name: "Open scores", exact: true });
  const name = "shortest-written.musicxml";
  const bytes = await shortestSource();
  const choose = async () => {
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button("Import score…").click()]);
    await chooser.setFiles({ name, mimeType: "application/xml", buffer: bytes });
    await review.getByText(name, { exact: true }).waitFor();
    await window.settle();
  };
  const notesAndRests = (score: Page) => [passage(score, 0), passage(score, 1)];
  const plainPosition = "Bar 1, beat 1 7/64";
  const tripletPosition = "Bar 2, beat 1 7/96";
  try {
    const original = (await window.change("9")).page;
    const originalTab = tabs.locator(`[data-document="${original.score.session}"]`);
    await choose();
    await review.getByRole("button", { name: "Decline", exact: true }).click();
    await window.settle();
    expect(await originalTab.getAttribute("aria-selected")).toBe("true");
    expect(await window.text()).toContain("fret 9");
    expect(await button("Undo").isEnabled()).toBe(true);
    await choose();
    expect(await approve.count(), (await review.innerText()).trim()).toBe(1);
    const [approval] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session/import" &&
          response.request().postDataJSON()?.call === "importAccept",
      ),
      approve.click(),
    ]);
    const { page: initial } = await answer<ImportAccepted>(approval);
    if (!initial) throw new Error("Missing the imported short rhythm.");
    await window.settle();
    expect(initial.score.session).not.toBe(original.score.session);
    expect(initial.canUndo).toBe(false);
    expect(initial.canRedo).toBe(false);
    const before = notesAndRests(initial);
    const expected = [
      { ratio: null, restAt: "7/128", attacks: ["0", "7/64"], frets: [2, 4] },
      { ratio: { actual: 3, normal: 2 }, restAt: "7/192", attacks: ["0", "7/96"], frets: [5, 7] },
    ];
    for (const [index, { ratio, restAt, attacks, frets }] of expected.entries()) {
      const shortest = value("hundredTwentyEighth", 2, ratio);
      expect(before[index]?.slice(0, 3)).toEqual([
        { kind: "notes", onset: attacks[0], value: shortest, stops: [{ string: 1, fret: frets[0] }] },
        { kind: "rest", onset: restAt, value: shortest, stops: [] },
        { kind: "notes", onset: attacks[1], value: shortest, stops: [{ string: 1, fret: frets[1] }] },
      ]);
    }
    await selectLinked(window, "7", tripletPosition);
    await selectLinked(window, "4", plainPosition);

    const drawing = await page.locator(".drawing > div").elementHandle();
    if (!drawing) throw new Error("Missing the initial score drawing.");
    const edited = await window.change("3");
    expect(edited.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(edited.page.score.revision).toBe("1");
    const after = notesAndRests(edited.page);
    const changed = before.map((bar, index) =>
      index === 0
        ? bar.map((cell, cellIndex) => (cellIndex === 2 ? { ...cell, stops: [{ string: 1, fret: 3 }] } : cell))
        : bar,
    );
    expect(after).toEqual(changed);
    await expect.poll(() => drawing.evaluate((node) => node.isConnected)).toBe(false);
    await selectLinked(window, "3", plainPosition);
    await selectLinked(window, "7", tripletPosition);
    const undone = await window.change(shortcuts.undo);
    expect(undone.page.canUndo).toBe(false);
    expect(notesAndRests(undone.page)).toEqual(before);
    const redone = await window.change(shortcuts.redo);
    expect(redone.page.canRedo).toBe(false);
    expect(notesAndRests(redone.page)).toEqual(changed);

    const saved = await project(window, "save", () => button("Save project").click());
    if (saved.kind !== "saved") throw new Error("The new short rhythm was not saved.");
    await button(/^Project library, Project \d+ · Saved$/).click();
    await project(window, "closeProject", () => button("Close project…").click());
    expect(await originalTab.getAttribute("aria-selected")).toBe("true");
    expect(await window.text()).toContain("fret 9");
    expect(await button("Undo").isEnabled()).toBe(true);

    const reopened = await desk.open({ width: 1440, height: 1000 });
    try {
      await reopened.page.getByRole("button", { name: /^Project library,/ }).click();
      const result = await project(reopened, "open", () =>
        reopened.page.getByRole("button", { name: `Open Project ${saved.project.id}`, exact: true }).click(),
      );
      if (result.kind !== "opened") throw new Error("The short-rhythm project did not reopen.");
      expect(result.page.score.session).not.toBe(initial.score.session);
      expect(result.page.canUndo).toBe(false);
      expect(result.page.canRedo).toBe(false);
      expect(notesAndRests(result.page)).toEqual(changed);
      await selectLinked(reopened, "3", plainPosition);
      await selectLinked(reopened, "7", tripletPosition);
      expect(reopened.complaints).toEqual([]);
    } finally {
      await reopened.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
