import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  type Click,
  currentBar,
  currentStop,
  Editor,
  pitchAtCaret,
  selectedNote,
  type TuningDraft,
} from "../src/editor/editor.ts";
import { parseOpenPitch } from "../src/editor/tuning.ts";
import { CallError } from "../src/session/port.ts";
import type { Intent, PageRequest, Submitted } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

function state(editor: Editor) {
  const current = editor.state();
  if (!current) throw new Error("Missing open score.");
  return current;
}

function draft(editor: Editor) {
  const basis = editor.beginTuning(state(editor));
  if (!basis) throw new Error("Missing electric tuning draft.");
  return basis;
}

function tune(basis: TuningDraft, string: number, text: string) {
  const pitch = parseOpenPitch(text);
  if (!pitch) throw new Error(`Invalid test pitch ${text}`);
  return basis.tuning.map((original, index) => (index + 1 === string ? pitch : original));
}

function clickAt(editor: Editor, string: number): Click {
  const point = currentStop(state(editor));
  const { page, selected } = state(editor);
  return {
    score: page.score,
    staff: page.staff,
    measure: point.measure,
    onset: point.onset,
    view: "tab",
    inside: null,
    string,
    place: null,
    note: selected,
  };
}

async function enter(editor: Editor, string: number, fret: number) {
  await editor.perform({ do: "click", click: { ...clickAt(editor, string), note: null } });
  for (const digit of String(fret)) await editor.perform({ do: "digit", digit: Number(digit) });
}

test.each([
  { preserve: "frets", fret: 0, midi: 38, step: "D" },
  { preserve: "pitches", fret: 2, midi: 40, step: "E" },
] as const)("keep $preserve adapts an open E with one history step", async ({ preserve, fret, midi, step }) => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("electricGuitar6");
  await enter(editor, 6, 0);
  await editor.perform({ do: "time", by: 1 });
  await enter(editor, 6, 0);
  const before = state(editor);
  expect(currentStop(before).onset).toBe("1");
  const note = before.selected;
  expect(note).toBeTruthy();
  const basis = draft(editor);
  const tuning = tune(basis, 6, "D2");
  submit.mockClear();

  await expect(editor.applyTuning(basis, tuning, preserve, [])).resolves.toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(1);
  const call = submit.mock.calls[0];
  if (!call) throw new Error("Missing retune operation.");
  expect(call[0].action).toEqual({
    do: "edit",
    edits: [{ do: "retuneElectric", part: basis.part, tuning, preserve, choices: [] }],
  });
  expect(state(editor).page.score.revision).toBe(String(BigInt(basis.revision) + 1n));
  expect(currentStop(state(editor))).toEqual(currentStop(before));
  expect(selectedNote(state(editor))).toMatchObject({
    note,
    stop: { string: 6, fret },
    written: { step, alteration: 0, octave: 3 },
    midi,
  });
  expect(editor.finishTuning(basis)).toBe(true);
  await editor.perform({ do: "undo" });
  expect(currentStop(state(editor))).toEqual(currentStop(before));
  expect(selectedNote(state(editor))).toMatchObject({ note, midi: 40, stop: { string: 6, fret: 0 } });
  const undone = state(editor).page.score.revision;
  const replay = await rust.submit(...call);
  expect(replay.reply).toMatchObject({ result: "done", operation: call[0].operation });
  expect(replay.page.score.revision).toBe(undone);
  await editor.perform({ do: "redo" });
  expect(currentStop(state(editor))).toEqual(currentStop(before));
  expect(selectedNote(state(editor))).toMatchObject({ note, midi, stop: { string: 6, fret } });
});

test("a needed fingering is explicit, bounded to its draft and keeps the selected note", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("electricGuitar6");
  await enter(editor, 1, 0);
  const basis = draft(editor);
  const before = state(editor);
  const note = before.selected;
  if (!note) throw new Error("Missing original open E.");
  const tuning = tune(basis, 1, "F4");
  submit.mockClear();

  expect(await editor.applyTuning(basis, tuning, "pitches", [{ note, string: 2 }])).toMatchObject({ kind: "refused" });
  expect(submit).not.toHaveBeenCalled();

  const first = await editor.applyTuning(basis, tuning, "pitches", []);
  expect(first).toMatchObject({
    kind: "refused",
    retuneChoices: [
      {
        note,
        bar: 1,
        onset: "0",
        string: 1,
        pitch: { step: "E", alteration: 0, octave: 4 },
        stops: [
          { string: 2, fret: 5 },
          { string: 3, fret: 9 },
          { string: 4, fret: 14 },
          { string: 5, fret: 19 },
          { string: 6, fret: 24 },
        ],
      },
    ],
  });
  expect(state(editor).page).toBe(before.page);
  expect(await editor.applyTuning(basis, tuning, "pitches", [{ note, string: 1 }])).toMatchObject({ kind: "refused" });
  expect(await editor.applyTuning(basis, tune(basis, 1, "F♯4"), "pitches", [{ note, string: 2 }])).toMatchObject({
    kind: "refused",
  });
  expect(await editor.applyTuning(basis, tuning, "frets", [{ note, string: 2 }])).toMatchObject({ kind: "refused" });
  expect(submit).toHaveBeenCalledTimes(1);

  editor.clearTuningChoices(basis);
  expect(await editor.applyTuning(basis, tuning, "pitches", [{ note, string: 2 }])).toMatchObject({ kind: "refused" });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(await editor.applyTuning(basis, tuning, "pitches", [])).toEqual(first);
  expect(await editor.applyTuning(basis, tuning, "pitches", [{ note, string: 2 }])).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(3);
  expect(submit.mock.calls[2]?.[0].operation).not.toBe(submit.mock.calls[1]?.[0].operation);
  expect(state(editor)).toMatchObject({ string: 2, selected: note, view: "tab" });
  expect(selectedNote(state(editor))).toMatchObject({ note, midi: 64, stop: { string: 2, fret: 5 } });
  expect(editor.finishTuning(basis)).toBe(true);

  await editor.perform({ do: "undo" });
  expect(state(editor)).toMatchObject({ string: 1, selected: note });
  await editor.perform({ do: "redo" });
  expect(state(editor)).toMatchObject({ string: 2, selected: note });
});

test("an impossible bass retune refuses without choices, mutation or a history step", async () => {
  const editor = new Editor(rust);
  await editor.open("electricGuitar6");
  await enter(editor, 6, 0);
  const before = state(editor);
  const basis = draft(editor);
  const result = await editor.applyTuning(basis, tune(basis, 6, "F2"), "pitches", []);
  expect(result.kind).toBe("refused");
  expect(result).not.toHaveProperty("retuneChoices");
  expect(state(editor).page).toBe(before.page);
  expect(editor.finishTuning(basis)).toBe(true);
  await editor.perform({ do: "undo" });
  expect(selectedNote(state(editor))).toBeNull();
  expect(state(editor).page.canUndo).toBe(false);
});

test("invalid, unchanged and retired drafts send no request", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  expect(editor.beginTuning(state(editor))).toBeNull();
  await editor.open("electricGuitar6");
  await editor.perform({ do: "digit", digit: 2 });
  expect(editor.beginTuning(state(editor))).toBeNull();
  await editor.perform({ do: "cancel" });
  const basis = draft(editor);
  await expect(editor.applyTuning(basis, basis.tuning, "frets", [])).resolves.toMatchObject({ kind: "refused" });
  const invalid = [{ step: "A", octave: 6, alteration: 0 } as const, ...basis.tuning.slice(1)];
  await expect(editor.applyTuning(basis, invalid, "frets", [])).resolves.toMatchObject({ kind: "refused" });
  await expect(editor.applyTuning({ ...basis }, tune(basis, 6, "D2"), "frets", [])).resolves.toMatchObject({
    kind: "refused",
  });
  expect(editor.finishTuning(basis)).toBe(true);
  await editor.open("electricGuitar6");
  const next = draft(editor);
  expect(next.session).not.toBe(basis.session);
  expect(editor.finishTuning(basis)).toBe(false);
  await expect(editor.applyTuning(basis, tune(basis, 6, "D2"), "frets", [])).resolves.toMatchObject({
    kind: "refused",
  });
  expect(submit).not.toHaveBeenCalled();
  expect(editor.finishTuning(next)).toBe(true);
});

test("a different operation at the draft revision fences it without retargeting", async () => {
  const submit = vi.fn(async (intent: Intent, request: PageRequest) => {
    const other = await rust.submit(
      {
        ...intent,
        operation: "00000000000000000000000000000001",
        action: { do: "edit", edits: [{ do: "setSongMetadata", title: "Current", artist: "", author: "" }] },
      },
      request,
    );
    expect(other.reply).toMatchObject({ result: "done" });
    return rust.submit(intent, request);
  });
  const editor = new Editor({ ...rust, submit });
  await editor.open("electricGuitar6");
  const basis = draft(editor);
  const tuning = tune(basis, 6, "D2");
  expect(await editor.applyTuning(basis, tuning, "frets", [])).toMatchObject({ kind: "conflict" });
  expect(state(editor).page.songMetadata?.title).toBe("Current");
  expect(await editor.applyTuning(basis, tuning, "frets", [])).toMatchObject({ kind: "conflict" });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(editor.finishTuning(basis)).toBe(true);
  expect(draft(editor).tuning).toEqual(basis.tuning);
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((accept, refuse) => {
    resolve = accept;
    reject = refuse;
  });
  return { promise, resolve, reject };
}

test("Check consumes only the original retune after a lost response", async () => {
  const first = deferred<Submitted>();
  const second = deferred<Submitted>();
  const pending = [first, second];
  const submit = vi.fn(
    (intent: Intent, request: PageRequest) => pending.shift()?.promise ?? rust.submit(intent, request),
  );
  const editor = new Editor({ ...rust, submit });
  await editor.open("electricGuitar6");
  const before = state(editor);
  const basis = draft(editor);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const applying = editor.applyTuning(basis, tune(basis, 6, "D2"), "frets", []);
    expect(editor.finishTuning(basis)).toBe(false);
    await vi.advanceTimersByTimeAsync(10_001);
    expect(await applying).toMatchObject({ kind: "uncertain" });
    expect(submit).toHaveBeenCalledTimes(2);
    const original = submit.mock.calls[0];
    const retry = submit.mock.calls[1];
    if (!original || !retry) throw new Error("Missing exact retry.");
    expect(retry[0]).toBe(original[0]);
    expect(retry[1]).toBe(original[1]);
    expect(editor.finishTuning(basis)).toBe(false);
    expect(await editor.applyTuning(basis, tune(basis, 6, "F2"), "frets", [])).toMatchObject({ kind: "uncertain" });
    await expect(editor.open("guitar")).rejects.toThrow("tuning");

    first.resolve(await rust.submit(...original));
    await vi.advanceTimersByTimeAsync(0);
    expect(state(editor).page).toBe(before.page);
    expect(await editor.checkTuning(basis)).toEqual({ kind: "applied" });
    expect(submit).toHaveBeenCalledTimes(2);
    expect(currentStop(state(editor))).toEqual(currentStop(before));
    expect(editor.finishTuning(basis)).toBe(true);
    await editor.open("guitar");
    second.reject(new CallError("closedSession", "The earlier score closed."));
    await vi.advanceTimersByTimeAsync(0);
    expect(state(editor).page.score.session).not.toBe(basis.session);
    expect(editor.tuningAvailable()).toBe(false);
  } finally {
    vi.useRealTimers();
  }
});

test("retired electric ink cannot move the caret even when its note still exists", async () => {
  const editor = new Editor(rust);
  await editor.open("electricGuitar6");
  await enter(editor, 1, 0);
  const ink = { ...clickAt(editor, 1), view: "staff" } as const;
  const basis = draft(editor);
  expect(await editor.applyTuning(basis, tune(basis, 6, "D2"), "frets", [])).toEqual({ kind: "applied" });
  expect(editor.finishTuning(basis)).toBe(true);
  const changedInk = { ...clickAt(editor, 1), view: "staff" } as const;

  await editor.perform({ do: "click", click: ink });
  expect(state(editor).view).toBe("tab");

  const undo = editor.perform({ do: "undo" });
  const queued = editor.perform({ do: "click", click: changedInk });
  await Promise.all([undo, queued]);
  expect(state(editor).view).toBe("tab");
  expect(state(editor).selected).toBe(ink.note);
  await editor.perform({ do: "click", click: ink });
  expect(state(editor).view).toBe("tab");

  await editor.open("electricGuitar6");
  await editor.perform({ do: "click", click: changedInk });
  expect(state(editor).view).toBe("tab");
});

test("empty electric staff stays on the projected ladder through a retune and history", async () => {
  const editor = new Editor(rust);
  await editor.open("electricGuitar9");
  const bottom = currentBar(state(editor)).ladder[0];
  if (!bottom) throw new Error("Missing electric staff ladder.");
  await editor.perform({
    do: "click",
    click: { ...clickAt(editor, 9), string: null, view: "staff", place: bottom.place },
  });
  const basis = draft(editor);
  const top = parseOpenPitch("G6");
  if (!top) throw new Error("Missing valid top pitch.");
  const tuning = basis.tuning.map(() => top);
  expect(await editor.applyTuning(basis, tuning, "frets", [])).toEqual({ kind: "applied" });
  expect(editor.finishTuning(basis)).toBe(true);
  expect(pitchAtCaret(state(editor))).toBeDefined();
  await editor.perform({ do: "undo" });
  expect(pitchAtCaret(state(editor))).toBeDefined();
  await editor.perform({ do: "redo" });
  expect(pitchAtCaret(state(editor))).toBeDefined();
});

test.each([
  { score: "electricGuitar6", string: 1, midi: 88, step: "E", alteration: 0, octave: 7 },
  { score: "electricGuitar9", string: 9, midi: 49, step: "C", alteration: 1, octave: 4 },
] as const)("entering 24 on $score accepts the highest fret and rejects 25", async (example) => {
  const editor = new Editor(rust);
  await editor.open(example.score);
  await enter(editor, example.string, 24);
  const note = selectedNote(state(editor));
  expect(note).toMatchObject({
    stop: { string: example.string, fret: 24 },
    midi: example.midi,
    written: { step: example.step, alteration: example.alteration, octave: example.octave },
  });
  const revision = state(editor).page.score.revision;
  await enter(editor, example.string, 25);
  expect(selectedNote(state(editor))).toEqual(note);
  expect(state(editor).page.score.revision).toBe(revision);
});

test("the project-open projection retains electric identity, spelling and a usable empty-staff place", async () => {
  const builder = new Editor(rust);
  await builder.open("guitar");
  const scratch = state(builder).page;
  await builder.open("electricGuitar9");
  const original = draft(builder);
  const tuning = tune(original, 9, "B♭1");
  expect(await builder.applyTuning(original, tuning, "frets", [])).toEqual({ kind: "applied" });
  expect(builder.finishTuning(original)).toBe(true);
  const saved = state(builder).page;

  // Exercise the client project transition with an actual Rust score projection.
  // Project storage and reopening across processes are covered by the mounted checks.
  const reader = new Editor({
    open: async () => scratch,
    read: rust.read,
    submit: rust.submit,
    project: async () => ({ kind: "opened", id: "1", page: { ...saved, project: { id: "1", dirty: false } } }),
  });
  await reader.open("guitar");
  await reader.openProject("1");
  expect(state(reader).page.project).toEqual({ id: "1", dirty: false });
  expect(pitchAtCaret(state(reader))).toBeDefined();
  const restored = draft(reader);
  expect(restored.highestFret).toBe(24);
  expect(restored.tuning).toEqual(tuning);
  expect(reader.finishTuning(restored)).toBe(true);
});

test("keeping pitch preserves a spelled staff place past the new empty ladder", async () => {
  const editor = new Editor(rust);
  await editor.open("electricGuitar6");
  const original = draft(editor);
  expect(await editor.applyTuning(original, tune(original, 6, "E-1"), "frets", [])).toEqual({ kind: "applied" });
  expect(editor.finishTuning(original)).toBe(true);
  await enter(editor, 6, 0);
  await editor.perform({ do: "semitone", by: 1 });
  const low = clickAt(editor, 6).note;
  await enter(editor, 1, 0);
  const high = clickAt(editor, 1).note;
  if (!low || !high || low === high) throw new Error("Missing chord tones.");
  const click = { ...clickAt(editor, 6), string: null, view: "staff" } as const;
  await editor.perform({ do: "click", click: { ...click, note: low } });
  const basis = draft(editor);
  const written = { step: "E", alteration: 1, octave: 0 };
  expect(pitchAtCaret(state(editor))).toEqual(written);
  const place = state(editor).place;

  expect(await editor.applyTuning(basis, tune(basis, 6, "F-1"), "pitches", [])).toEqual({ kind: "applied" });
  expect(editor.finishTuning(basis)).toBe(true);
  expect(state(editor)).toMatchObject({ place, selected: low, view: "staff" });
  expect(pitchAtCaret(state(editor))).toEqual(written);
  const { ladder } = currentBar(state(editor));
  expect(ladder.some((step) => step.place === place)).toBe(false);
  const upper = ladder.find(({ pitch }) => pitch.step === "E" && pitch.octave === 5);
  if (!upper) throw new Error("Missing upper chord position.");
  const currentInk = { ...click, score: state(editor).page.score };
  await editor.perform({ do: "click", click: { ...currentInk, note: null, place: upper.place - 1 } });
  expect(state(editor)).toMatchObject({ place: upper.place, selected: high });
  await editor.perform({ do: "click", click: { ...currentInk, note: high, place: upper.place } });
  expect(state(editor)).toMatchObject({ place: upper.place, selected: high });
  await editor.perform({ do: "click", click: { ...currentInk, note: low, place } });
  expect(state(editor)).toMatchObject({ place, selected: low });
  await editor.perform({ do: "line", by: 1 });
  expect(state(editor).place).toBe(place + 1);
  await editor.perform({ do: "line", by: -1 });
  expect(state(editor)).toMatchObject({ place, selected: low });
  expect(pitchAtCaret(state(editor))).toEqual(written);

  await editor.perform({ do: "time", by: 1 });
  expect(selectedNote(state(editor))).toBeNull();
  expect(pitchAtCaret(state(editor))).toEqual(currentBar(state(editor)).ladder[0]?.pitch);
  expect(state(editor).place).toBeGreaterThan(place);
});

test("retune history recovers its original caret across score windows only from the accepted revision", async () => {
  let wrongRevision = false;
  const read = vi.fn(async (session: string, request: PageRequest) => {
    const page = await rust.read(session, request);
    return wrongRevision
      ? { ...page, score: { ...page.score, revision: String(BigInt(page.score.revision) + 1n) } }
      : page;
  });
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, read, submit });
  await editor.open("electricGuitar6");
  for (let i = 0; i < 2; i += 1) {
    await editor.perform({ do: "selectAllBars" });
    await editor.bars("duplicate");
  }
  expect(state(editor).page.score.measureCount).toBe(32);
  await editor.perform({ do: "goto", bar: 1 });
  await enter(editor, 6, 0);
  await editor.perform({ do: "goto", bar: 20 });
  await editor.perform({ do: "time", by: 1 });
  const before = currentStop(state(editor));
  expect(before).toMatchObject({ number: 20, onset: "1", event: null });
  const basis = draft(editor);
  expect(await editor.applyTuning(basis, tune(basis, 6, "D2"), "frets", [])).toEqual({ kind: "applied" });
  expect(editor.finishTuning(basis)).toBe(true);
  read.mockClear();
  submit.mockClear();

  await editor.perform({ do: "undo" });
  expect(currentStop(state(editor))).toEqual(before);
  await editor.perform({ do: "redo" });
  expect(currentStop(state(editor))).toEqual(before);
  expect(read).toHaveBeenCalledTimes(2);
  expect(read).toHaveBeenLastCalledWith(
    basis.session,
    expect.objectContaining({ caret: { measure: before.measure, onset: before.onset } }),
  );
  expect(submit).toHaveBeenCalledTimes(2);

  const actualRevision = state(editor).page.score.revision;
  wrongRevision = true;
  await editor.perform({ do: "undo" });
  expect(state(editor).page.score.revision).toBe(String(BigInt(actualRevision) + 1n));
  expect(currentStop(state(editor)).number).toBe(1);
  expect(submit).toHaveBeenCalledTimes(3);
  expect(read).toHaveBeenCalledTimes(3);
});
