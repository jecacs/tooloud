import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Name, Pitch, Stop } from "@too-loud/notation-adapter";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-tuning-"));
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

test("the electric chooser accepts fret 24 on the first string while ordinary Guitar keeps 22", async () => {
  const window = await desk.open();
  try {
    const ordinary = await window.change("2", "2");
    expect(ordinary.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(ordinary.page.score.parts[0]?.instrument).toMatchObject({ highestFret: 22 });
    expect(await tuningControls(window).opener.count()).toBe(0);
    const ordinaryRefusal = await window.change("2", "3");
    expect(ordinaryRefusal.reply).toMatchObject({
      result: "refused",
      refusal: { reason: "fretOutOfRange", message: "There is no fret 23. The highest fret is 22." },
    });
    expect(ordinaryRefusal.page.score).toEqual(ordinary.page.score);
    expect(await window.text()).toBe("Bar 1, beat 1, string 1: D7, sounds D6, string 1 fret 22, quarter");

    await window.choose("electricGuitar6");
    expect(await window.text()).toBe("Bar 1, beat 1, string 1: empty");
    const entered = await window.change("2", "4");
    expect(entered.reply, "Electric 6 must accept TAB fret 24").toMatchObject({
      result: "done",
      change: { kind: "edited" },
    });
    expect(entered.page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0]).toMatchObject({
      kind: "notes",
      onset: "0",
      value: { base: "quarter", dots: 0, tuplet: null },
      notes: [
        {
          stop: { string: 1, fret: 24 },
          midi: 88,
          sounding: { step: "E", alteration: 0, octave: 6 },
          written: { step: "E", alteration: 0, octave: 7 },
        },
      ],
    });
    expect(await window.text()).toBe("Bar 1, beat 1, string 1: E7, sounds E6, string 1 fret 24, quarter");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const focused = (control: ReturnType<typeof button>) =>
  control.evaluate((element) => element === document.activeElement);

const pitch = (step: Pitch["step"], octave: number, alteration = 0): Pitch => ({ step, alteration, octave });
const standardSix = [pitch("E", 4), pitch("B", 3), pitch("G", 3), pitch("D", 3), pitch("A", 2), pitch("E", 2)];
const dropD = [...standardSix.slice(0, 5), pitch("D", 2)];

const firstBarNotes = (page: Page) =>
  page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells.filter((cell) => cell.kind === "notes") ?? [];

function tuningOf(page: Page) {
  const part = page.score.parts[0];
  if (part?.instrument.kind !== "fretted") throw new Error("Missing the fretted instrument.");
  return part.instrument.strings.map(({ open }) => open);
}

function tuningControls(window: Window) {
  const track = window.page.getByRole("tabpanel", { name: "Track", exact: true });
  const dialog = window.page.getByRole("dialog", { name: "Tuning", exact: true });
  return {
    opener: track.getByRole("button", { name: "Edit tuning", exact: true }),
    dialog,
    field: (string: number) => dialog.getByRole("textbox", { name: `String ${string} pitch`, exact: true }),
    action: (name: string) => dialog.getByRole("button", { name, exact: true }),
    preset: dialog.getByRole("combobox", { name: "Tuning preset", exact: true }),
    keep: dialog.getByRole("button", { name: "Keep the Fingering", exact: true }),
    adjust: dialog.getByRole("button", { name: "Adjust the Fingering", exact: true }),
    fingering: (number: number) => dialog.getByRole("combobox", { name: `Fingering ${number}`, exact: true }),
  };
}

interface RetuneChoice {
  readonly note: Name;
  readonly string: number;
}

interface RetuneDecision {
  readonly note: Name;
  readonly bar: number;
  readonly onset: string;
  readonly string: number;
  readonly pitch: Pitch;
  readonly stops: readonly Stop[];
}

/** Extends the starting client's wire shape for this checked host refusal. */
type RetuneSubmission = Omit<Submitted, "reply"> & {
  readonly reply:
    | Exclude<Submitted["reply"], { result: "refused" }>
    | {
        readonly result: "refused";
        readonly refusal: Extract<Submitted["reply"], { result: "refused" }>["refusal"] & {
          readonly retuneChoices?: readonly RetuneDecision[];
        };
      };
};

async function call<T>(window: Window, name: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const body = response.request().postDataJSON();
      return body?.call === name && (action === undefined || body.action === action);
    }),
    run(),
  ]);
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  await window.settle();
  return { request: response.request().postDataJSON(), value: result.ok };
}

const confirmTuning = (window: Window, preserve: "frets" | "pitches") => {
  const { keep, adjust } = tuningControls(window);
  return call<RetuneSubmission>(window, "submit", () => (preserve === "frets" ? keep : adjust).click());
};

async function expectConfirmation(tune: ReturnType<typeof tuningControls>, enabled: boolean) {
  expect(await tune.keep.isEnabled(), "Keep the Fingering").toBe(enabled);
  expect(await tune.adjust.isEnabled(), "Adjust the Fingering").toBe(enabled);
}

function expectRetune(
  result: Awaited<ReturnType<typeof confirmTuning>>,
  before: Page,
  tuning: readonly Pitch[],
  preserve: "frets" | "pitches",
  choices: readonly RetuneChoice[] = [],
) {
  expect(result.request.intent).toMatchObject({
    session: before.score.session,
    expected: before.score.revision,
    operation: expect.stringMatching(/^[0-9a-f]{32}$/u),
  });
  const part = before.score.parts[0]?.part;
  expect(part).toBeTypeOf("string");
  expect(result.request.intent.action).toEqual({
    do: "edit",
    edits: [{ do: "retuneElectric", part, tuning, preserve, choices }],
  });
}

const nextRevision = (before: Page) => (BigInt(before.score.revision) + 1n).toString();

function expectEdited(result: RetuneSubmission, before: Page, tuning: readonly Pitch[]) {
  expect(result.reply).toMatchObject({ result: "done", revision: nextRevision(before), change: { kind: "edited" } });
  expect(result.page.score.revision).toBe(nextRevision(before));
  expect(result.page.canUndo).toBe(true);
  expect(result.page.canRedo).toBe(false);
  expect(tuningOf(result.page)).toEqual(tuning);
}

function watchSubmissions(window: Window) {
  const requests: unknown[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") {
      requests.push(request.postDataJSON());
    }
  });
  return requests;
}

test("Drop D keeps frets or pitches on the same selected quarter and rejects an impossible change", async () => {
  const window = await desk.open();
  const tune = tuningControls(window);
  try {
    await window.choose("electricGuitar6");
    await window.press("ArrowRight");
    await window.change("0");
    await window.press("ArrowLeft", ...Array(5).fill("ArrowDown"));
    const before = (await window.change("0")).page;
    const [low, high] = firstBarNotes(before);
    const lowNote = low?.notes[0];
    if (!low || !lowNote || !high) throw new Error("Missing the two open quarters.");
    const originalCaret = "Bar 1, beat 1, string 6: E3, sounds E2, string 6 fret 0, quarter";
    expect(await window.text()).toBe(originalCaret);
    const requests = watchSubmissions(window);

    await tune.opener.click();
    expect(await tune.preset.inputValue()).toBe("standard");
    await expectConfirmation(tune, false);
    await tune.preset.selectOption({ label: "Drop D", value: "dropD" });
    await expectConfirmation(tune, true);
    expect(await tune.field(6).inputValue()).toBe("D2");
    expect(await window.text()).toBe(originalCaret);
    await window.settle();
    expect(requests).toEqual([]);

    const keepFrets = await confirmTuning(window, "frets");
    expectRetune(keepFrets, before, dropD, "frets");
    expectEdited(keepFrets.value, before, dropD);
    expect(requests).toHaveLength(1);
    expect(firstBarNotes(keepFrets.value.page)).toEqual([
      { ...low, notes: [{ ...lowNote, midi: 38, written: pitch("D", 3), sounding: pitch("D", 2) }] },
      high,
    ]);
    const droppedCaret = "Bar 1, beat 1, string 6: D3, sounds D2, string 6 fret 0, quarter";
    expect(await window.text()).toBe(droppedCaret);
    expect(await tune.dialog.count()).toBe(0);
    expect(await focused(tune.opener)).toBe(true);

    const history = (name: "Undo" | "Redo") =>
      call<Submitted>(window, "submit", () => button(window, name).click()).then(({ value }) => value);
    const undone = await history("Undo");
    const originalReply = keepFrets.value.reply;
    if (originalReply.result !== "done" || originalReply.change.kind !== "edited") {
      throw new Error("Missing the retune transaction.");
    }
    if (undone.reply.result !== "done" || undone.reply.change.kind !== "undone") {
      throw new Error("Missing the Undo transaction.");
    }
    expect(undone.reply.change.transaction).not.toBe(originalReply.change.transaction);
    expect(undone.page.score.revision).toBe(nextRevision(keepFrets.value.page));
    expect(tuningOf(undone.page)).toEqual(standardSix);
    expect(firstBarNotes(undone.page)).toEqual([low, high]);
    expect(await window.text()).toBe(originalCaret);

    const redone = await history("Redo");
    if (redone.reply.result !== "done" || redone.reply.change.kind !== "redone") {
      throw new Error("Missing the Redo transaction.");
    }
    const transactions = [originalReply.change, undone.reply.change, redone.reply.change].map(
      (change) => change.transaction,
    );
    expect(transactions.every((name) => name.length > 0)).toBe(true);
    expect(new Set(transactions).size).toBe(3);
    expect(redone.page.score.revision).toBe(nextRevision(undone.page));
    expect(tuningOf(redone.page)).toEqual(dropD);
    expect(firstBarNotes(redone.page)).toEqual(firstBarNotes(keepFrets.value.page));
    expect(await window.text()).toBe(droppedCaret);

    const restored = await history("Undo");
    expect(requests).toHaveLength(4);
    await tune.opener.click();
    await tune.preset.selectOption("dropD");
    const keepPitches = await confirmTuning(window, "pitches");
    expectRetune(keepPitches, restored.page, dropD, "pitches");
    expectEdited(keepPitches.value, restored.page, dropD);
    expect(firstBarNotes(keepPitches.value.page)).toEqual([
      { ...low, notes: [{ ...lowNote, stop: { string: 6, fret: 2 } }] },
      high,
    ]);
    const keptCaret = "Bar 1, beat 1, string 6: E3, sounds E2, string 6 fret 2, quarter";
    expect(await window.text()).toBe(keptCaret);

    await tune.opener.click();
    await tune.field(6).fill("F2");
    const impossible = await confirmTuning(window, "pitches");
    expectRetune(impossible, keepPitches.value.page, [...standardSix.slice(0, 5), pitch("F", 2)], "pitches");
    expect(impossible.value.reply).toMatchObject({ result: "refused", refusal: { choices: [] } });
    expect(impossible.value.page.score).toEqual(keepPitches.value.page.score);
    expect(await tune.dialog.getByRole("alert").innerText()).toMatch(/\S/u);
    expect(await tune.fingering(1).count()).toBe(0);
    expect(await tune.field(6).inputValue()).toBe("F2");
    expect(await window.text()).toBe(keptCaret);
    await tune.action("Cancel").click();
    expect(await tune.dialog.count()).toBe(0);
    expect(await focused(tune.opener)).toBe(true);
    expect(requests).toHaveLength(6);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("even a single alternate string needs a fresh explicit fingering choice", async () => {
  const window = await desk.open();
  const tune = tuningControls(window);
  try {
    await window.choose("electricGuitar6");
    const before = (await window.change("0")).page;
    const [first] = firstBarNotes(before);
    const note = first?.notes[0];
    if (!first || !note) throw new Error("Missing the first-string open quarter.");
    const requests = watchSubmissions(window);

    await tune.opener.click();
    for (const string of [1, 3, 4, 5, 6]) await tune.field(string).fill("F4");
    const tuning = [pitch("F", 4), pitch("B", 3), ...Array<Pitch>(4).fill(pitch("F", 4))];
    const pending = [
      {
        note: note.note,
        bar: 1,
        onset: "0",
        string: 1,
        pitch: pitch("E", 4),
        stops: [{ string: 2, fret: 5 }],
      },
    ];
    const firstAttempt = await confirmTuning(window, "pitches");
    expectRetune(firstAttempt, before, tuning, "pitches");
    expect(firstAttempt.value.reply).toMatchObject({
      result: "refused",
      refusal: { reason: "retuneChoices", choices: [] },
    });
    if (firstAttempt.value.reply.result !== "refused") throw new Error("Missing the fingering refusal.");
    expect(firstAttempt.value.reply.refusal.retuneChoices).toStrictEqual(pending);
    expect(firstAttempt.value.page.score).toEqual(before.score);
    expect(await tune.dialog.innerText()).toMatch(/Bar 1.+0.+string 1.+E4/isu);
    const choice = tune.fingering(1);
    expect(await choice.inputValue()).toBe("");
    expect(await tune.adjust.isDisabled()).toBe(true);
    expect(await tune.keep.isEnabled()).toBe(true);
    expect(await choice.getByRole("option", { name: "String 2, fret 5", exact: true }).getAttribute("value")).toBe("2");
    await choice.selectOption("2");
    expect(await tune.adjust.isEnabled()).toBe(true);
    await tune.field(1).fill("F♯4");
    expect(await choice.count()).toBe(0);
    const revised = [pitch("F", 4, 1), ...tuning.slice(1)];
    const secondAttempt = await confirmTuning(window, "pitches");
    expectRetune(secondAttempt, before, revised, "pitches");
    if (secondAttempt.value.reply.result !== "refused") throw new Error("The changed tuning must ask again.");
    expect(secondAttempt.value.reply.refusal.retuneChoices).toStrictEqual(pending);
    expect(await choice.inputValue()).toBe("");
    expect(await tune.adjust.isDisabled()).toBe(true);
    await choice.selectOption("2");

    await tune.preset.selectOption("standard");
    expect(await choice.count()).toBe(0);
    await expectConfirmation(tune, false);
    await tune.field(1).fill("F♯4");
    for (const string of [3, 4, 5, 6]) await tune.field(string).fill("F4");
    const thirdAttempt = await confirmTuning(window, "pitches");
    expectRetune(thirdAttempt, before, revised, "pitches");
    if (thirdAttempt.value.reply.result !== "refused") throw new Error("The new draft must ask again.");
    expect(thirdAttempt.value.reply.refusal.retuneChoices).toStrictEqual(pending);
    expect(await choice.inputValue()).toBe("");
    expect(await tune.adjust.isDisabled()).toBe(true);
    await choice.selectOption("2");

    const picked = await confirmTuning(window, "pitches");
    expectRetune(picked, before, revised, "pitches", [{ note: note.note, string: 2 }]);
    expectEdited(picked.value, before, revised);
    expect(firstBarNotes(picked.value.page)).toEqual([
      { ...first, notes: [{ ...note, stop: { string: 2, fret: 5 } }] },
    ]);
    expect(await tune.dialog.count()).toBe(0);
    expect(await window.text()).toBe("Bar 1, beat 1, string 2: E5, sounds E4, string 2 fret 5, quarter");
    expect(requests).toHaveLength(4);
    expect(
      new Set([firstAttempt, secondAttempt, thirdAttempt, picked].map(({ request }) => request.intent.operation)).size,
    ).toBe(4);

    await tune.opener.click();
    await tune.field(2).fill("F4");
    await tune.field(3).fill("B3");
    const movedOpen = [pitch("F", 4, 1), pitch("F", 4), pitch("B", 3), ...revised.slice(3)];
    const offersThird = await confirmTuning(window, "pitches");
    expectRetune(offersThird, picked.value.page, movedOpen, "pitches");
    if (offersThird.value.reply.result !== "refused") throw new Error("Missing the new fingering refusal.");
    expect(offersThird.value.reply.refusal.retuneChoices).toStrictEqual([
      { ...pending[0], string: 2, stops: [{ string: 3, fret: 5 }] },
    ]);
    await choice.selectOption("3");

    const kept = await confirmTuning(window, "frets");
    expectRetune(kept, picked.value.page, movedOpen, "frets");
    expectEdited(kept.value, picked.value.page, movedOpen);
    expect(firstBarNotes(kept.value.page)).toMatchObject([
      { notes: [{ note: note.note, midi: 70, stop: { string: 2, fret: 5 } }] },
    ]);
    expect(await tune.dialog.count()).toBe(0);
    expect(requests).toHaveLength(6);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

async function tabTo(window: Window, target: ReturnType<typeof button>) {
  for (let count = 0; count < 48; count++) {
    if (await focused(target)) return;
    await window.press("Tab");
  }
  throw new Error("The control could not be reached with Tab.");
}

test("a 720 × 480 tuning draft scrolls and preserves both flat spellings through Save and a fresh window", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const tune = tuningControls(window);
  try {
    await window.choose("electricGuitar9");
    await window.press(...Array(9).fill("ArrowDown"));
    const before = (await window.change("2", "4")).page;
    const [bar] = firstBarNotes(before);
    const nineAt24 = {
      stop: { string: 9, fret: 24 },
      midi: 49,
      sounding: pitch("C", 3, 1),
      written: pitch("C", 4, 1),
    };
    expect(bar?.notes).toMatchObject([nineAt24]);
    const caret = "Bar 1, beat 1, string 9: C♯4, sounds C♯3, string 9 fret 24, quarter";
    expect(await window.text()).toBe(caret);
    const requests = watchSubmissions(window);

    await window.togglePane("Inspector");
    await tune.opener.focus();
    await window.press("Enter");
    await tune.dialog.waitFor();
    expect(await tune.dialog.getByRole("textbox").count()).toBe(9);
    expect(await tune.dialog.innerText()).toMatch(/\b24 frets\b/iu);
    expect(await tune.preset.getByRole("option", { name: "Drop D", exact: true }).count()).toBe(0);
    await expectConfirmation(tune, false);
    expect(await tune.field(1).inputValue()).toBe("E4");
    expect(await tune.field(9).inputValue()).toBe("C♯1");

    await tune.action("Raise string 1").click();
    expect(await tune.field(1).inputValue()).toBe("F4");
    await tune.action("Lower string 1").click();
    expect(await tune.field(1).inputValue()).toBe("E4");
    await tune.field(1).fill("G6");
    await expectConfirmation(tune, true);
    for (const invalid of ["", "H2", "C##4", "G♯6", "B-2"]) {
      await tune.field(1).fill(invalid);
      expect(await tune.keep.isDisabled(), invalid).toBe(true);
      expect(await tune.adjust.isDisabled(), invalid).toBe(true);
    }
    await tune.preset.selectOption({ label: "Standard", value: "standard" });
    expect(await tune.field(1).inputValue()).toBe("E4");
    await expectConfirmation(tune, false);
    await tune.field(1).fill("E♭4");
    await expectConfirmation(tune, true);
    await tune.action("Cancel").click();
    expect(await tune.dialog.count()).toBe(0);
    expect(await focused(tune.opener)).toBe(true);

    await window.press("Enter");
    expect(await tune.field(1).inputValue()).toBe("E4");
    await tune.field(1).fill("C-1");
    await expectConfirmation(tune, true);
    await window.press("Escape");
    expect(await tune.dialog.count()).toBe(0);
    expect(await focused(tune.opener)).toBe(true);
    expect(await window.text()).toBe(caret);
    expect(requests).toEqual([]);

    await window.press("Enter");
    await tune.field(1).focus();
    await tabTo(window, tune.field(9));
    const lastRowInSight = await tune.field(9).evaluate((input) => {
      const { x, y, width, height } = input.getBoundingClientRect();
      return document.elementFromPoint(x + width / 2, y + height / 2) === input;
    });
    expect(lastRowInSight).toBe(true);
    expect(
      await tune.field(9).evaluate((input) => {
        for (let area = input.parentElement; area && !(area instanceof HTMLDialogElement); area = area.parentElement) {
          if (/^(auto|scroll)$/u.test(getComputedStyle(area).overflowY) && area.scrollHeight > area.clientHeight) {
            return true;
          }
        }
        return false;
      }),
    ).toBe(true);

    await tune.field(7).fill("B♭1");
    await tune.field(8).fill("Gb1");
    await tune.field(9).focus();
    for (const action of [tune.keep, tune.action("Cancel"), tune.adjust]) {
      await tabTo(window, action);
      const bounds = await action.boundingBox();
      if (!bounds) throw new Error("Missing a focused tuning action.");
      expect(bounds.x).toBeGreaterThanOrEqual(0);
      expect(bounds.x + bounds.width).toBeLessThanOrEqual(720);
      expect(bounds.y).toBeGreaterThanOrEqual(0);
      expect(bounds.y + bounds.height).toBeLessThanOrEqual(480);
    }
    expect(requests).toEqual([]);

    const first = await call<RetuneSubmission>(window, "submit", () => window.press("Enter"));
    const flatTuning = [...standardSix, pitch("B", 1, -1), pitch("G", 1, -1), pitch("C", 1, 1)];
    expectRetune(first, before, flatTuning, "pitches");
    expectEdited(first.value, before, flatTuning);
    expect(firstBarNotes(first.value.page)).toEqual([bar]);
    expect(await tune.dialog.count()).toBe(0);
    expect(await window.text()).toBe(caret);

    await tune.opener.click();
    expect(await tune.field(7).inputValue()).toBe("B♭1");
    expect(await tune.field(8).inputValue()).toBe("G♭1");
    await tune.field(6).fill("D2");
    const second = await confirmTuning(window, "frets");
    const updated = [...dropD, ...flatTuning.slice(6)];
    expectRetune(second, first.value.page, updated, "frets");
    expectEdited(second.value, first.value.page, updated);
    expect(firstBarNotes(second.value.page)).toEqual([bar]);
    expect(requests).toHaveLength(2);

    const { value: saved } = await call<ProjectResult>(
      window,
      "project",
      () => button(window, "Save project").click(),
      "save",
    );
    if (saved.kind !== "saved") throw new Error("Missing the saved project.");
    const id = saved.project.id;
    await button(window, `Project library, Project ${id} · Saved`).click();
    await call<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");

    const fresh = await desk.open();
    try {
      await button(fresh, /^Project library, Unsaved score/).click();
      const { value: reopened } = await call<ProjectResult>(
        fresh,
        "project",
        () => button(fresh, `Open Project ${id}`).click(),
        "open",
      );
      if (reopened.kind !== "opened") throw new Error("Missing the reopened project.");
      expect(reopened.page.score.session).not.toBe(before.score.session);
      expect(reopened.page).toMatchObject({ canUndo: false, project: { id, dirty: false } });
      expect(reopened.page.score.parts[0]?.instrument).toMatchObject({
        kind: "fretted",
        highestFret: 24,
        electricGuitar: true,
        capo: 0,
      });
      expect(tuningOf(reopened.page)).toEqual(updated);
      expect(firstBarNotes(reopened.page)).toMatchObject([{ onset: "0", notes: [nineAt24] }]);
      const [fret] = await fresh.frets();
      expect(fret?.text).toBe("24");
      await fresh.click(fret);
      expect(await fresh.text()).toBe(caret);
      const reopenedTune = tuningControls(fresh);
      await reopenedTune.opener.click();
      expect(await reopenedTune.field(6).inputValue()).toBe("D2");
      expect(await reopenedTune.field(7).inputValue()).toBe("B♭1");
      expect(await reopenedTune.field(8).inputValue()).toBe("G♭1");
      await expectConfirmation(reopenedTune, false);
      await fresh.press("Escape");
      expect(await focused(reopenedTune.opener)).toBe(true);
      expect(fresh.complaints).toEqual([]);
    } finally {
      await fresh.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
