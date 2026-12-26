import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  type Click,
  currentBar,
  currentCell,
  currentStop,
  Editor,
  type Gesture,
  selectedNote,
  type TechniqueKind,
  techniqueEdit,
} from "../src/editor/editor.ts";
import type { CaretStop, Edit, Intent, Page, Submitted } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

function state(editor: Editor) {
  const active = editor.state();
  if (!active) throw new Error("Missing open score.");
  return active;
}

async function makeChord(editor: Editor) {
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 3 });
  await editor.perform({ do: "confirm" });
  await editor.perform({ do: "line", by: -1 });
  await editor.perform({ do: "digit", digit: 2 });
  await editor.perform({ do: "confirm" });
}

function edit(editor: Editor, kind: TechniqueKind = "setLetRing") {
  const request = techniqueEdit(state(editor), kind);
  if (!request) throw new Error("Missing eligible tone.");
  return request;
}

function toggle(editor: Editor, kind?: TechniqueKind) {
  return editor.perform(edit(editor, kind), state(editor).page.score, () => true);
}

function chord(editor: Editor) {
  const current = currentCell(state(editor));
  if (current.kind !== "notes") throw new Error("Missing chord.");
  return current.notes.map(({ note, stop, letRing }) => [note, stop?.string, stop?.fret, letRing]);
}

const techniqueKinds = ["setLetRing", "setPalmMute"] as const;
const submittedTechnique = ({ action }: Intent, kind: TechniqueKind = "setLetRing") =>
  action.do === "edit" && action.edits.some(({ do: name }) => name === kind);

test("Let ring marks only the selected tone of a newly formed chord", async () => {
  const editor = new Editor(rust);
  await makeChord(editor);
  const before = currentCell(state(editor));
  expect(before).toMatchObject({
    kind: "notes",
    notes: [{ stop: { string: 1, fret: 3 } }, { stop: { string: 2, fret: 2 } }],
  });
  const selected = selectedNote(state(editor));
  if (!selected) throw new Error("Missing selected tone.");
  await editor.perform({ do: "setLetRing", note: selected.note, enabled: true }, state(editor).page.score, () => true);
  const cell = currentCell(state(editor));
  if (cell.kind !== "notes" || before.kind !== "notes") throw new Error("Missing chord.");
  expect(cell.notes).toEqual([before.notes[0], { ...before.notes[1], letRing: true }]);
  expect(cell.value).toEqual(before.value);
  const first = cell.notes[0]?.note;

  await editor.perform({ do: "undo" });
  expect(chord(editor)).toEqual([
    [first, 1, 3, undefined],
    [selected.note, 2, 2, undefined],
  ]);
  await editor.perform({ do: "redo" });
  expect(chord(editor)).toEqual([
    [first, 1, 3, undefined],
    [selected.note, 2, 2, true],
  ]);
  expect(selectedNote(state(editor))?.note).toBe(selected.note);

  await editor.perform({ do: "digit", digit: 4 });
  await editor.perform({ do: "confirm" });
  expect(chord(editor)).toEqual([
    [first, 1, 3, undefined],
    [selected.note, 2, 4, true],
  ]);
  await toggle(editor);
  expect(chord(editor)).toEqual([
    [first, 1, 3, undefined],
    [selected.note, 2, 4, undefined],
  ]);
});

test("rapid requests admit one edit and lost acknowledgement retries keep the operation and revision", async () => {
  const attempts: Intent[] = [];
  const editor = new Editor({
    ...rust,
    submit: async (intent, page) => {
      const answer = await rust.submit(intent, page);
      if (submittedTechnique(intent)) {
        attempts.push(intent);
        if (attempts.length === 1) throw new Error("lost answer");
      }
      return answer;
    },
  });
  await makeChord(editor);
  await Promise.all([toggle(editor), toggle(editor)]);
  expect(attempts).toHaveLength(2);
  expect(attempts[1]).toEqual(attempts[0]);
  expect(chord(editor).map((tone) => tone[3])).toEqual([undefined, true]);
  await editor.perform({ do: "undo" });
  expect(chord(editor).map((tone) => tone[3])).toEqual([undefined, undefined]);
  expect(chord(editor).map((tone) => tone.slice(1, 3))).toEqual([
    [1, 3],
    [2, 2],
  ]);
});

test("a stale acknowledgement refuses the toggle and Enter does not apply it at the newer revision", async () => {
  const attempts: Intent[] = [];
  const editor = new Editor({
    ...rust,
    submit: async (intent, page) => {
      if (submittedTechnique(intent)) {
        attempts.push(intent);
        if (attempts.length === 1) {
          const note = selectedNote(state(editor))?.note;
          if (!note) throw new Error("Missing selected tone.");
          const intervening = await rust.submit(
            {
              ...intent,
              operation: "00000000000000000000000000000001",
              action: { do: "edit", edits: [{ do: "changeFret", note, stop: { string: 2, fret: 5 } }] },
            },
            page,
          );
          expect(intervening.reply.result).toBe("done");
        }
      }
      return rust.submit(intent, page);
    },
  });
  await makeChord(editor);
  await toggle(editor);
  expect(state(editor).problem).toMatchObject({
    kind: "refused",
    message: expect.stringContaining("try Let ring again"),
  });
  expect(chord(editor).map((tone) => tone.slice(1))).toEqual([
    [1, 3, undefined],
    [2, 5, undefined],
  ]);
  await editor.perform({ do: "confirm" });
  expect(attempts).toHaveLength(1);
  expect(chord(editor).map((tone) => tone[3])).toEqual([undefined, undefined]);

  await toggle(editor);
  expect(attempts).toHaveLength(2);
  expect(chord(editor).map((tone) => tone.slice(1))).toEqual([
    [1, 3, undefined],
    [2, 5, true],
  ]);
});

test.each(techniqueKinds)("a retired drawing, pending fret or range never admits %s", async (kind) => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await makeChord(editor);
  const initial = state(editor);
  const request = edit(editor, kind);
  submit.mockClear();

  await editor.perform(request, initial.page.score);
  await editor.perform(request, initial.page.score, () => false);
  let placed = true;
  const retired = editor.perform(request, initial.page.score, () => placed);
  placed = false;
  await retired;

  const digit = editor.perform({ do: "digit", digit: 1 });
  const pending = editor.perform(request, initial.page.score, () => true);
  await Promise.all([digit, pending]);
  expect(state(editor).typed).toBe("1");
  expect(techniqueEdit(state(editor), kind)).toBeNull();
  await editor.perform(request, initial.page.score, () => true);
  expect(state(editor).typed).toBe("1");
  await editor.perform({ do: "cancel" });

  const bar = currentStop(state(editor));
  await editor.selectBars(bar, bar, state(editor).page.score);
  expect(techniqueEdit(state(editor), kind)).toBeNull();
  await editor.perform(request, initial.page.score, () => true);
  expect(submit).not.toHaveBeenCalled();
  expect(chord(editor).map((tone) => tone.slice(1))).toEqual([
    [1, 3, undefined],
    [2, 2, undefined],
  ]);
});

test("an unanswered fingering question is left open by a stale palette gesture", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 3 });
  await editor.perform({ do: "confirm" });
  const request = edit(editor);
  await editor.perform({ do: "view", view: "staff" });
  await editor.perform({ do: "letter", letter: "D" });
  expect(state(editor).problem?.kind).toBe("choose");
  expect(techniqueEdit(state(editor), "setLetRing")).toBeNull();
  await editor.perform(request, state(editor).page.score, () => true);
  expect(state(editor).problem?.kind).toBe("choose");
  await editor.perform({ do: "cancel" });
  expect(chord(editor).map((tone) => tone.slice(1))).toEqual([[1, 3, undefined]]);
});

test("an empty or pitched score cannot use yesterday's note; activating another guitar affects that track alone", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  expect(techniqueEdit(state(editor), "setLetRing")).toBeNull();

  await editor.open("guitarDuo");
  const original = edit(editor);
  const first = state(editor).page;
  const second = first.score.parts[1]?.staves[0]?.staff;
  if (!second) throw new Error("Missing second guitar.");
  const changeTrack = editor.selectTrack(second, first.score);
  const fromOldSheet = editor.perform(original, first.score, () => true);
  await Promise.all([changeTrack, fromOldSheet]);
  expect(state(editor).page.staff).toBe(second);

  await editor.perform(original, first.score, () => true);
  await editor.perform(original, state(editor).page.score, () => true);
  expect(chord(editor).map((tone) => tone[3])).toEqual([undefined]);
  await toggle(editor);
  expect(chord(editor).map((tone) => tone[3])).toEqual([true]);
  await editor.selectTrack(first.staff, state(editor).page.score);
  expect(chord(editor).map((tone) => tone[3])).toEqual([undefined]);

  await editor.open("piano");
  await editor.perform({ do: "confirm" });
  expect(selectedNote(state(editor))).toMatchObject({ stop: null });
  const pitched = state(editor).page.score;
  expect(techniqueEdit(state(editor), "setLetRing")).toBeNull();
  await editor.perform(original, pitched, () => true);
  expect(state(editor).page.score).toBe(pitched);
});

test("fret input queued on the same drawing follows the acknowledged technique and its note identity", async () => {
  const editor = new Editor(rust);
  await makeChord(editor);
  const drawn = state(editor).page.score;
  const request = edit(editor);
  const marker = editor.perform(request, drawn, () => true);
  const refret = editor.perform({ do: "digit", digit: 4 }, drawn);
  await Promise.all([marker, refret]);
  expect(selectedNote(state(editor))).toMatchObject({
    note: request.note,
    stop: { string: 2, fret: 4 },
    letRing: true,
  });

  await editor.perform({ do: "undo" });
  expect(selectedNote(state(editor))).toMatchObject({
    note: request.note,
    stop: { string: 2, fret: 2 },
    letRing: true,
  });
  await editor.perform({ do: "undo" });
  await editor.perform(request, drawn, () => true);
  expect(selectedNote(state(editor))).toMatchObject({ note: request.note, stop: { string: 2, fret: 2 } });
  expect(selectedNote(state(editor))?.letRing).toBeUndefined();
  expect(state(editor).page.canRedo).toBe(true);
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((ready) => {
    resolve = ready;
  });
  return { promise, resolve };
}

function holdTechnique(intervene: () => readonly Edit[] = () => [], kind: TechniqueKind = "setLetRing") {
  const arrived = deferred<Submitted>();
  const release = deferred<void>();
  let holding = true;
  const submit = vi.fn<RustPort["submit"]>(async (intent, page) => {
    if (!holding || !submittedTechnique(intent, kind)) return rust.submit(intent, page);
    holding = false;
    const edits = intervene();
    if (edits.length) {
      const newer = await rust.submit(
        {
          ...intent,
          operation: "00000000000000000000000000000002",
          action: { do: "edit", edits },
        },
        page,
      );
      expect(newer.reply.result).toBe("done");
    }
    const result = await rust.submit(intent, page);
    arrived.resolve(result);
    await release.promise;
    return result;
  });
  const read = vi.fn(rust.read);
  return {
    editor: new Editor({ ...rust, submit, read }),
    kind,
    submit,
    read,
    arrived: arrived.promise,
    release: release.resolve,
  };
}

test.each(["deletion", "replacement"])("a stale mark after %s fences dependent edits and Undo", async (conflict) => {
  const { editor, submit, arrived, release } = holdTechnique(() => {
    const active = state(editor);
    const { note } = edit(editor);
    const { measure, onset } = currentStop(active);
    const { staff, voice } = active.page;
    const remove: Edit = { do: "deleteNote", note };
    if (conflict === "deletion") return [remove];
    return [
      remove,
      {
        do: "insertFret",
        at: { staff, voice, measure, onset },
        value: { base: "quarter", dots: 0, tuplet: null },
        stop: { string: 1, fret: 9 },
      },
    ];
  });
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 7 });
  const original = edit(editor).note;
  const drawn = state(editor).page.score;
  submit.mockClear();

  const mark = toggle(editor);
  const stale = await arrived;
  const keys: Gesture[] = [
    { do: "digit", digit: 1 },
    { do: "digit", digit: 5 },
    { do: "semitone", by: 1 },
    { do: "addTone" },
    { do: "undo" },
  ];
  const pending = keys.map((gesture) => editor.perform(gesture, drawn));
  release();
  await Promise.all([mark, ...pending]);

  expect(stale.reply.result).toBe("stale");
  expect(submit).toHaveBeenCalledTimes(1);
  expect(state(editor)).toMatchObject({
    noteInputRevision: "2",
    page: { score: { revision: "2" } },
    problem: { kind: "refused" },
    typed: "",
  });
  const refreshed = selectedNote(state(editor));
  if (conflict === "replacement") {
    expect(refreshed).toMatchObject({ stop: { string: 1, fret: 9 } });
    expect(refreshed?.note).not.toBe(original);
  } else {
    expect(currentCell(state(editor)).kind).toBe("space");
  }
  await editor.perform({ do: "digit", digit: 4 }, state(editor).page.score);
  const fresh = selectedNote(state(editor));
  expect(fresh).toMatchObject({ stop: { string: 1, fret: 4 } });
  expect(fresh?.note).not.toBe(original);
  if (refreshed) expect(fresh?.note).toBe(refreshed.note);
  expect(fresh?.letRing).toBeUndefined();
});

test("a stale mark with the same tone still present leaves queued fret input bound to that tone", async () => {
  const { editor, arrived, release } = holdTechnique(() => [
    {
      do: "changeFret",
      note: edit(editor).note,
      stop: { string: 1, fret: 9 },
    },
  ]);
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 7 });
  const note = edit(editor).note;
  const drawn = state(editor).page.score;
  const mark = toggle(editor);
  const stale = await arrived;
  const digit = editor.perform({ do: "digit", digit: 4 }, drawn);
  release();
  await Promise.all([mark, digit]);

  expect(stale.reply.result).toBe("stale");
  expect(state(editor).noteInputRevision).toBeUndefined();
  expect(selectedNote(state(editor))).toMatchObject({ note, stop: { string: 1, fret: 4 } });
  expect(selectedNote(state(editor))?.letRing).toBeUndefined();
});

test("a queued click can anchor a surviving tone after stale target loss while Undo stays fenced", async () => {
  const { editor, submit, arrived, release } = holdTechnique(() => [{ do: "deleteNote", note: edit(editor).note }]);
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 7 });
  await editor.perform({ do: "time", by: 1 });
  await editor.perform({ do: "digit", digit: 8 });
  const keep = edit(editor).note;
  const second = currentStop(state(editor));
  await editor.perform({ do: "time", by: -1 });
  const drawn = state(editor).page;
  submit.mockClear();

  const mark = toggle(editor);
  const stale = await arrived;
  const click = editor.perform({
    do: "click",
    click: {
      score: drawn.score,
      view: "tab",
      staff: drawn.staff,
      measure: second.measure,
      onset: second.onset,
      inside: null,
      string: null,
      place: null,
      note: keep,
    },
  });
  const undo = editor.perform({ do: "undo" });
  const digit = editor.perform({ do: "digit", digit: 5 }, drawn.score);
  release();
  await Promise.all([mark, click, undo, digit]);

  expect(stale.reply.result).toBe("stale");
  expect(submit.mock.calls.map(([{ action }]) => action)).toEqual([
    { do: "edit", edits: [{ do: "setLetRing", note: expect.any(String), enabled: true }] },
    { do: "edit", edits: [{ do: "changeFret", note: keep, stop: { string: 1, fret: 5 } }] },
  ]);
  expect(selectedNote(state(editor))).toMatchObject({ note: keep, stop: { string: 1, fret: 5 } });
});

test.each(techniqueKinds)("the palette observes the queue and held %s acknowledgement", async (kind) => {
  const { editor, arrived, release } = holdTechnique(undefined, kind);
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 7 });
  const start = state(editor);
  const available: boolean[] = [editor.techniqueAvailable()];
  const stop = editor.subscribeTechniqueAvailability(() => {
    const next = editor.techniqueAvailable();
    if (next !== available.at(-1)) available.push(next);
  });
  const mark = toggle(editor, kind);
  const answer = await arrived;
  expect(state(editor)).toBe(start);
  expect(editor.techniqueAvailable()).toBe(false);
  release();
  await mark;
  stop();

  expect(answer.reply.result).toBe("done");
  expect(available).toEqual([true, false, true]);
  expect(selectedNote(state(editor))).toMatchObject({ [kind === "setLetRing" ? "letRing" : "palmMute"]: true });
});

test.each([false, true])(
  "a stale mark preserves the painted string when another tone occupies it: %s",
  async (occupied) => {
    const { editor, submit, arrived, release } = holdTechnique(() => {
      const active = state(editor);
      const cell = currentCell(active);
      if (cell.kind !== "notes") throw new Error("Missing chord.");
      const note = edit(editor).note;
      const edits: Edit[] = [{ do: "changeFret", note, stop: { string: 2, fret: 9 } }];
      const other = cell.notes.find((tone) => tone.note !== note);
      if (other) edits.push({ do: "changeFret", note: other.note, stop: { string: 1, fret: 8 } });
      return edits;
    });
    await editor.open("guitar");
    await editor.perform({ do: "digit", digit: 7 });
    const original = edit(editor).note;
    let occupant: string | undefined;
    if (occupied) {
      await editor.perform({ do: "line", by: -1 });
      await editor.perform({ do: "line", by: -1 });
      await editor.perform({ do: "digit", digit: 8 });
      occupant = edit(editor).note;
      await editor.perform({ do: "line", by: 1 });
      await editor.perform({ do: "line", by: 1 });
    }
    const drawn = state(editor).page.score;
    const revision = occupied ? "3" : "2";
    submit.mockClear();

    const mark = toggle(editor);
    const stale = await arrived;
    const digit = editor.perform({ do: "digit", digit: 5 }, drawn);
    const undo = editor.perform({ do: "undo" });
    release();
    await Promise.all([mark, digit, undo]);

    expect(stale.reply.result).toBe("stale");
    expect(submit).toHaveBeenCalledTimes(1);
    expect(state(editor)).toMatchObject({
      noteInputRevision: revision,
      page: { score: { revision } },
      string: 1,
      problem: { kind: "refused" },
    });
    expect(selectedNote(state(editor))?.note).toBe(occupant);
    expect(chord(editor)).toContainEqual([original, 2, 9, undefined]);
    expect(chord(editor)).toHaveLength(occupied ? 2 : 1);
    if (occupant) expect(chord(editor)).toContainEqual([occupant, 1, 8, undefined]);

    await editor.perform({ do: "digit", digit: 4 }, state(editor).page.score);
    expect(selectedNote(state(editor))).toMatchObject({ midi: 68, stop: { string: 1, fret: 4 } });
    if (occupant) expect(selectedNote(state(editor))?.note).toBe(occupant);
    expect(chord(editor)).toContainEqual([original, 2, 9, undefined]);
    expect(chord(editor)).toHaveLength(2);
  },
);

test("a named click from before the string move cannot retarget its queued digit", async () => {
  const { editor, submit, arrived, release } = holdTechnique(() => [
    {
      do: "changeFret",
      note: edit(editor).note,
      stop: { string: 2, fret: 9 },
    },
  ]);
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 7 });
  const original = edit(editor).note;
  const drawn = state(editor).page;
  const { measure, onset } = currentStop(state(editor));
  const click: Gesture = {
    do: "click",
    click: {
      score: drawn.score,
      view: "tab",
      staff: drawn.staff,
      measure,
      onset,
      inside: null,
      string: null,
      place: null,
      note: original,
    },
  };
  submit.mockClear();

  const mark = toggle(editor);
  const stale = await arrived;
  const pendingClick = editor.perform(click);
  const digit = editor.perform({ do: "digit", digit: 5 }, drawn.score);
  release();
  await Promise.all([mark, pendingClick, digit]);

  expect(stale.reply.result).toBe("stale");
  expect(submit).toHaveBeenCalledTimes(1);
  expect(state(editor)).toMatchObject({ string: 1, selected: null, noteInputRevision: "2" });
  expect(chord(editor)).toEqual([[original, 2, 9, undefined]]);

  const refreshed = state(editor).page.score;
  await editor.perform({ ...click, click: { ...click.click, score: refreshed } });
  expect(state(editor)).toMatchObject({ string: 2, selected: original });
  await editor.perform({ do: "digit", digit: 6 }, refreshed);
  expect(chord(editor)).toEqual([[original, 2, 6, undefined]]);
});

test.each([1, 2])("a historic mark receipt with a newer page respects the target on string %i", async (string) => {
  const arrived = deferred<Submitted>();
  const release = deferred<void>();
  const attempts: Intent[] = [];
  const submit = vi.fn<RustPort["submit"]>(async (intent, page) => {
    const result = await rust.submit(intent, page);
    if (!submittedTechnique(intent)) return result;
    attempts.push(intent);
    if (attempts.length === 1) {
      expect(result.reply).toMatchObject({ result: "done", revision: "2" });
      const newer = await rust.submit(
        {
          ...intent,
          expected: "2",
          operation: "00000000000000000000000000000003",
          action: { do: "edit", edits: [{ do: "changeFret", note: edit(editor).note, stop: { string, fret: 9 } }] },
        },
        page,
      );
      expect(newer.reply).toMatchObject({ result: "done", revision: "3" });
      throw new Error("The mark reply was lost.");
    }
    arrived.resolve(result);
    await release.promise;
    return result;
  });
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 7 });
  const original = edit(editor).note;
  const drawn = state(editor).page.score;
  submit.mockClear();

  const mark = toggle(editor);
  const replay = await arrived.promise;
  const digit = editor.perform({ do: "digit", digit: 5 }, drawn);
  release.resolve();
  await Promise.all([mark, digit]);

  expect(replay.reply).toMatchObject({ result: "done", operation: attempts[0]?.operation, revision: "2" });
  expect(replay.page.score.revision).toBe("3");
  expect(attempts).toHaveLength(2);
  expect(attempts[1]).toEqual(attempts[0]);
  if (string === 1) {
    expect(submit).toHaveBeenCalledTimes(3);
    expect(state(editor).noteInputRevision).toBeUndefined();
    expect(state(editor).page.score.revision).toBe("4");
    expect(chord(editor)).toEqual([[original, 1, 5, true]]);
  } else {
    expect(submit).toHaveBeenCalledTimes(2);
    expect(state(editor)).toMatchObject({ noteInputRevision: "3", page: { score: { revision: "3" } }, string: 1 });
    expect(chord(editor)).toEqual([[original, 2, 9, true]]);
  }
});

function holdReadAfterLostReplies(move: boolean, kind: TechniqueKind) {
  const submitted = deferred<Submitted>();
  const loseFirst = deferred<void>();
  const refreshed = deferred<Page>();
  const deliverRead = deferred<void>();
  const attempts: Intent[] = [];
  const submit = vi.fn<RustPort["submit"]>(async (intent, page) => {
    if (!submittedTechnique(intent, kind)) return rust.submit(intent, page);
    attempts.push(intent);
    if (attempts.length === 1 && move) {
      const newer = await rust.submit(
        {
          ...intent,
          operation: "00000000000000000000000000000004",
          action: { do: "edit", edits: [{ do: "changeFret", note: edit(editor).note, stop: { string: 2, fret: 9 } }] },
        },
        page,
      );
      expect(newer.reply).toMatchObject({ result: "done", revision: "2" });
    }
    const answer = await rust.submit(intent, page);
    if (attempts.length === 1) {
      submitted.resolve(answer);
      await loseFirst.promise;
    }
    throw new Error("The mark reply was lost.");
  });
  const editor = new Editor({
    ...rust,
    submit,
    read: async (session, request) => {
      const page = await rust.read(session, request);
      refreshed.resolve(page);
      await deliverRead.promise;
      return page;
    },
  });
  return { editor, submit, attempts, submitted, loseFirst, refreshed, deliverRead };
}

test.each(
  techniqueKinds.flatMap((kind) => [
    { kind, name: "target moved", move: true, lateUndo: false },
    { kind, name: "deliberate Undo after Escape", move: true, lateUndo: true },
    { kind, name: "target unchanged and the lost operation is last", move: false, lateUndo: false },
  ]),
)("Escape reconciles a lost $kind with $name", async ({ kind, move, lateUndo }) => {
  const { editor, submit, attempts, submitted, loseFirst, refreshed, deliverRead } = holdReadAfterLostReplies(
    move,
    kind,
  );
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 7 });
  const original = edit(editor).note;
  const drawn = state(editor).page.score;
  submit.mockClear();

  const mark = toggle(editor, kind);
  const first = await submitted.promise;
  const earlyUndo = editor.perform({ do: "undo" });
  loseFirst.resolve();
  await mark;
  expect(state(editor).problem?.kind).toBe("lost");

  const cancelled = editor.perform({ do: "cancel" });
  const current = await refreshed.promise;
  expect(state(editor).page.score).toBe(drawn);
  const digitDuringRead = editor.perform({ do: "digit", digit: 5 }, drawn);
  const undoDuringRead = lateUndo ? editor.perform({ do: "undo" }) : undefined;
  deliverRead.resolve();
  await Promise.all([cancelled, earlyUndo, digitDuringRead, undoDuringRead]);

  expect(first.reply.result).toBe(move ? "stale" : "done");
  expect(current.score.revision).toBe("2");
  expect(attempts).toHaveLength(3);
  expect(attempts[1]).toEqual(attempts[0]);
  expect(attempts[2]).toEqual(attempts[0]);
  const actions = submit.mock.calls.map(([{ action }]) => (action.do === "edit" ? action.edits[0]?.do : action.do));
  expect(actions).toEqual([kind, kind, kind, ...(move ? (lateUndo ? ["undo"] : []) : ["undo", "changeFret"])]);
  const cell = currentCell(state(editor));
  expect(cell.kind === "notes" && cell.notes.some(({ palmMute }) => palmMute)).toBe(false);
  if (move) {
    expect(state(editor)).toMatchObject({ string: 1, noteInputRevision: "2", problem: null });
    expect(state(editor).page.score.revision).toBe(lateUndo ? "3" : "2");
    expect(chord(editor)).toEqual(lateUndo ? [[original, 1, 7, undefined]] : [[original, 2, 9, undefined]]);
  } else {
    expect(current.lastOperation).toBe(attempts[0]?.operation);
    expect(state(editor).noteInputRevision).toBeUndefined();
    expect(state(editor).page.score.revision).toBe("4");
    expect(chord(editor)).toEqual([[original, 1, 5, undefined]]);
  }
});

function clickAt(page: Page, stop: CaretStop, target: Pick<Click, "view" | "string" | "place" | "note">): Click {
  return { score: page.score, staff: page.staff, measure: stop.measure, onset: stop.onset, inside: null, ...target };
}

async function actBehindStaleClick(held: ReturnType<typeof holdTechnique>, click: Click, dependent: Gesture) {
  const { editor, arrived, release } = held;
  const mark = toggle(editor, held.kind);
  const stale = await arrived;
  const anchored = editor.perform({ do: "click", click });
  const queued = editor.perform(dependent, click.score);
  release();
  await Promise.all([mark, anchored, queued]);
  expect(stale.reply.result).toBe("stale");
}

test.each(techniqueKinds.flatMap((kind) => [1, 2, 3].map((string) => [kind, string] as const)))(
  "%s and a positional click on TAB string %i must keep the same occupant",
  async (kind, string) => {
    const held = holdTechnique(
      () => [{ do: "changeFret", note: edit(editor).note, stop: { string: 2, fret: 9 } }],
      kind,
    );
    const { editor, submit } = held;
    await editor.open("guitar");
    await editor.perform({ do: "digit", digit: 7 });
    const original = edit(editor).note;
    const drawn = state(editor).page;
    const click = clickAt(drawn, currentStop(state(editor)), { view: "tab", string, place: null, note: null });
    submit.mockClear();

    await actBehindStaleClick(held, click, { do: "digit", digit: 5 });

    expect(chord(editor)).toContainEqual([original, 2, 9, undefined]);
    if (string === 3) {
      expect(submit).toHaveBeenCalledTimes(2);
      expect(state(editor)).toMatchObject({ string: 3, page: { score: { revision: "3" } } });
      expect(selectedNote(state(editor))).toMatchObject({ stop: { string: 3, fret: 5 } });
    } else {
      expect(submit).toHaveBeenCalledTimes(1);
      expect(state(editor)).toMatchObject({ string: 1, selected: null, page: { score: { revision: "2" } } });
      expect(chord(editor)).toHaveLength(1);
      await editor.perform({ do: "digit", digit: 4 }, state(editor).page.score);
      expect(chord(editor)).toHaveLength(2);
      expect(chord(editor)).toContainEqual([original, 2, 9, undefined]);
      expect(selectedNote(state(editor))).toMatchObject({ midi: 68, stop: { string: 1, fret: 4 } });
    }
  },
);

test.each([
  { mode: "removed", other: false, replaced: false, sibling: false, named: false },
  { mode: "nearest changed to a sibling", other: true, replaced: false, sibling: false, named: false },
  { mode: "nearest tie lost its first tone", other: true, replaced: false, sibling: false, named: false, tied: true },
  { mode: "nearest replaced at the same pitch", other: true, replaced: true, sibling: false, named: false },
  { mode: "nearest is a surviving sibling", other: true, replaced: false, sibling: true, named: false },
  { mode: "named surviving sibling", other: true, replaced: false, sibling: true, named: true },
])("an old staff click with the target $mode", async ({ other, replaced, sibling, named, tied }) => {
  const held = holdTechnique(() => {
    const edits: Edit[] = [{ do: "deleteNote", note: edit(editor).note }];
    const event = currentStop(state(editor)).event;
    if (replaced && event) edits.push({ do: "addFret", event, stop: { string: 1, fret: 7 } });
    return edits;
  });
  const { editor, submit } = held;
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 7 });
  let otherNote: string | undefined;
  if (other) {
    await editor.perform({ do: "line", by: -1 });
    await editor.perform({ do: "digit", digit: tied ? 2 : 4 });
    if (tied) await editor.perform({ do: "confirm" });
    otherNote = edit(editor).note;
    await editor.perform({ do: "line", by: 1 });
  }
  const active = state(editor);
  const cell = currentCell(active);
  if (cell.kind !== "notes") throw new Error("Missing chord.");
  const pointed = cell.notes.find(({ note }) => note === (sibling ? otherNote : active.selected));
  const { ladder } = currentBar(active);
  const positionOf = (note: typeof pointed) =>
    ladder.find(({ pitch }) => pitch.step === note?.written?.step && pitch.octave === note.written.octave)?.place;
  const rung = positionOf(pointed);
  if (!pointed || rung === undefined) throw new Error("Missing staff target.");
  let place = rung;
  if (tied) {
    const otherRung = positionOf(cell.notes.find(({ note }) => note === otherNote));
    if (otherRung === undefined) throw new Error("Missing the other tied position.");
    expect(cell.notes[0]?.note).toBe(pointed.note);
    place = (rung + otherRung) / 2;
    expect(Number.isInteger(place)).toBe(true);
    expect(place).not.toBe(rung);
  }
  const click = clickAt(active.page, currentStop(active), {
    view: "staff",
    place: named ? null : place,
    note: named ? pointed.note : null,
    string: null,
  });
  submit.mockClear();

  await actBehindStaleClick(held, click, sibling ? { do: "digit", digit: 6 } : { do: "rest" });

  if (sibling) {
    expect(submit).toHaveBeenCalledTimes(2);
    expect(selectedNote(state(editor))).toMatchObject({ note: otherNote, stop: { string: 2, fret: 6 } });
  } else {
    expect(submit).toHaveBeenCalledTimes(1);
    expect(state(editor)).toMatchObject({ view: "tab", string: 1 });
    expect(state(editor).page.score.revision).toBe(other ? "3" : "2");
    expect(currentCell(state(editor)).kind).toBe(other ? "notes" : "space");
    if (otherNote) expect(chord(editor)).toContainEqual([otherNote, 2, tied ? 2 : 4, undefined]);
    if (replaced) expect(selectedNote(state(editor))?.note).not.toBe(pointed.note);
  }
});

test.each(techniqueKinds)("after stale %s a named click on a moved staff head needs fresh ink", async (kind) => {
  const held = holdTechnique(() => [{ do: "changeFret", note: edit(editor).note, stop: { string: 2, fret: 9 } }], kind);
  const { editor, submit } = held;
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 7 });
  const note = edit(editor).note;
  const active = state(editor);
  const click = clickAt(active.page, currentStop(active), { view: "staff", place: null, string: null, note });
  submit.mockClear();

  await actBehindStaleClick(held, click, { do: "digit", digit: 5 });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(state(editor)).toMatchObject({ view: "tab", string: 1, selected: null });
  expect(chord(editor)).toEqual([[note, 2, 9, undefined]]);

  const refreshed = state(editor).page.score;
  await editor.perform({ do: "click", click: { ...click, score: refreshed } });
  expect(state(editor)).toMatchObject({ view: "staff", string: 2, selected: note });
  await editor.perform({ do: "digit", digit: 5 }, refreshed);
  expect(chord(editor)).toEqual([[note, 2, 5, undefined]]);
});

test.each(["tab", "staff"] as const)("a verified interior empty stop accepts a dependent edit in %s", async (view) => {
  const held = holdTechnique(() => [{ do: "deleteNote", note: edit(editor).note }]);
  const { editor, submit } = held;
  await editor.open("guitar");
  await editor.perform({ do: "base", base: "eighth" });
  await editor.perform({ do: "digit", digit: 7 });
  const active = state(editor);
  const usesTab = view === "tab";
  const empty = active.page.stops.find(({ onset, number }) => number === 1 && onset === "3/2");
  const rung = currentBar(active).ladder.find(({ pitch }) => pitch.step === "E" && pitch.octave === 5);
  if (!empty || !rung) throw new Error("Missing interior empty target.");
  expect(empty).toMatchObject({ event: null, within: 0.5 });
  const click = clickAt(active.page, empty, {
    view,
    string: usesTab ? 1 : null,
    place: usesTab ? null : rung.place,
    note: null,
  });
  submit.mockClear();

  await actBehindStaleClick(held, click, usesTab ? { do: "digit", digit: 5 } : { do: "confirm" });

  expect(submit).toHaveBeenCalledTimes(2);
  expect(currentStop(state(editor)).onset).toBe("3/2");
  expect(selectedNote(state(editor))?.midi).toBe(usesTab ? 69 : 64);
});

test("an old missing stop is refused before a read could redirect the caret", async () => {
  const held = holdTechnique(() => {
    const active = state(editor);
    const measure = active.page.score.measures.find(({ number }) => number === 2)?.measure;
    if (!measure) throw new Error("Missing second bar.");
    return [
      { do: "deleteNote", note: edit(editor).note },
      {
        do: "insertFret",
        at: { staff: active.page.staff, voice: active.page.voice, measure, onset: "0" },
        value: { base: "whole", dots: 0, tuplet: null },
        stop: { string: 1, fret: 7 },
      },
    ];
  });
  const { editor, submit, read } = held;
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 7 });
  const active = state(editor);
  const old = active.page.stops.find(({ number, onset }) => number === 2 && onset === "1");
  if (!old) throw new Error("Missing painted stop.");
  const click = clickAt(active.page, old, { view: "tab", string: 1, place: null, note: null });
  submit.mockClear();

  await actBehindStaleClick(held, click, { do: "digit", digit: 5 });

  expect(submit).toHaveBeenCalledTimes(1);
  expect(read).not.toHaveBeenCalled();
  expect(currentStop(state(editor))).toMatchObject({ number: 1, onset: "0" });
  expect(state(editor)).toMatchObject({ view: "tab", string: 1, selected: null });

  await editor.perform({ do: "click", click: { ...click, score: state(editor).page.score } });
  expect(read).toHaveBeenCalledTimes(1);
  expect(currentStop(state(editor))).toMatchObject({ number: 2, onset: "0" });
  expect(selectedNote(state(editor))?.stop).toEqual({ string: 1, fret: 7 });
});
