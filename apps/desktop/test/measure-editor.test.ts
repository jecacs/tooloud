import type { Cell, ScoreWindow } from "@too-loud/notation-adapter";
import { describe, expect, test, vi } from "vitest";
import { currentStop, Editor, type EditorState, selectedNote } from "../src/editor/editor.ts";
import { CallError } from "../src/session/port.ts";
import type {
  BarPoint,
  Intent,
  Page,
  PageRequest,
  ProjectCall,
  ProjectResult,
  Reply,
  Submitted,
} from "../src/session/protocol.ts";
import { startRust } from "./rust.ts";

const quarter = { base: "quarter", dots: 0, tuplet: null } as const;
const fret = (digit: number) => ({ do: "digit", digit }) as const;
const nextBeat = { do: "time", by: 1 } as const;
const extend = { do: "extendBars", by: 1 } as const;
const initialRequest = { first: 1, count: 16, step: quarter, staff: null, voice: 1, caret: null } as const;
const clip = { token: "1234567890abcdef1234567890abcdef", count: 2 };
const locateInserted = "Bars inserted. Press Enter to locate the first new bar or Escape to keep the current caret.";
const occupied = {
  result: "refused",
  refusal: { reason: "replaceRequired", message: "Replace the contents of the selected bars?", choices: [] },
} as const;
const unchanged = ({ operation, expected }: Intent): Reply => ({
  result: "done",
  operation,
  revision: expected,
  change: { kind: "unchanged" },
});

function at(score: ScoreWindow, number: number): BarPoint {
  const match = score.measures.find((bar) => bar.number === number);
  if (!match) throw new Error(`Bar ${number} is outside the projected window`);
  return { measure: match.measure, number };
}

function now(editor: Editor): EditorState {
  const state = editor.state();
  if (!state) throw new Error("No score is open");
  return state;
}

function decision(editor: Editor) {
  const decision = now(editor).barDecision;
  if (!decision) throw new Error("No bar confirmation");
  return decision;
}

async function select(editor: Editor, from: number, to = from) {
  const { score } = now(editor).page;
  await editor.selectBars(at(score, from), at(score, to), score);
}

async function go(editor: Editor, number: number) {
  const { score } = now(editor).page;
  await editor.goToMeasure(at(score, number), score);
}

function music(editor: Editor, number: number) {
  const { score } = now(editor).page;
  const { measure } = at(score, number);
  return (
    score.parts[0]?.staves[0]?.bars
      .find((bar) => bar.measure === measure)
      ?.voices[0]?.cells.filter((cell) => cell.kind !== "space") ?? []
  );
}

function note(measure: number, fret: number, onset: string, suffix = ""): Cell {
  return {
    kind: "notes",
    event: `event-${measure}${suffix}`,
    onset,
    value: quarter,
    notes: [
      {
        note: `note-${measure}${suffix}`,
        written: null,
        sounding: null,
        midi: null,
        stop: { string: 1, fret },
        percussion: null,
        diagnostics: [],
      },
    ],
  };
}

function examplePage(
  request: PageRequest,
  options: {
    session?: string;
    revision?: string;
    clipboard?: Page["clipboard"];
    last?: string;
    undo?: boolean;
    redo?: boolean;
    cells?: Record<number, readonly Cell[]>;
    count?: number;
  } = {},
): Page {
  const { session = "score-one", revision = "0", last = null, undo = false, redo = false, count = 32 } = options;
  const selected =
    request.caret &&
    ("number" in request.caret ? request.caret.number : Number(request.caret.measure.split("-").at(-1)));
  const number = Math.max(1, Math.min(count, selected ?? request.first));
  const first = Math.max(1, Math.min(request.first, number, count - request.count + 1));
  const measures = Array.from({ length: Math.min(count, request.count) }, (_, index) => {
    const number = first + index;
    return { number, measure: `measure-${number}`, meter: { beats: 4, unit: 4 } };
  });
  const bars = measures.map(
    ({ number, measure }) =>
      ({
        measure,
        clef: "trebleOctaveDown",
        writtenKey: 0,
        ladder: [],
        voices: [
          {
            voice: 1,
            cells: ["0", "1"].map(
              (onset): Cell =>
                options.cells?.[number]?.find((cell) => cell.onset === onset) ?? {
                  kind: "space",
                  onset,
                  value: quarter,
                },
            ),
          },
        ],
      }) satisfies import("@too-loud/notation-adapter").BarView,
  );
  const stops = measures.flatMap(({ number, measure }, index) =>
    (bars[index]?.voices[0]?.cells ?? []).map((value, cell) => ({
      number,
      measure,
      onset: value.onset,
      beat: String(cell + 1),
      cell,
      within: 0,
      event: value.kind === "space" ? null : value.event,
    })),
  );
  const onset = request.caret?.onset;
  const caret = stops.findIndex(
    (stop) =>
      stop.number === number && stop.onset === (onset === "last" ? "1" : onset === "first" || !onset ? "0" : onset),
  );
  return {
    score: {
      session,
      revision,
      measureCount: count,
      measures,
      parts: [
        {
          part: "part",
          instrument: { kind: "fretted", strings: [], highestFret: 22, capo: 0 },
          staves: [{ staff: "staff", bars }],
        },
      ],
    },
    staff: "staff",
    voice: 1,
    stops,
    caret,
    lastOperation: last,
    canUndo: undo,
    canRedo: redo,
    ...(options.clipboard ? { clipboard: options.clipboard } : {}),
  };
}

test("selects bars 16–17 on checked windows, copies without an edit, pastes captured music, and undoes and redoes", async () => {
  const original = { 16: [note(16, 5, "1")], 17: [note(17, 7, "0")] };
  const altered = { ...original, 16: [note(16, 9, "1")] };
  const pasted = { ...altered, 18: [note(18, 5, "1", "-new")], 19: [note(19, 7, "0", "-new")] };
  let revision = "0";
  let cells = original;
  let clipboard: Page["clipboard"] = null;
  let last: string | undefined;
  const project = (request: PageRequest) =>
    examplePage(request, {
      revision,
      cells,
      clipboard,
      ...(last ? { last } : {}),
      undo: revision !== "0",
      redo: revision === "3",
    });
  const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
    const { action, operation, expected } = intent;
    expect(expected).toBe(revision);
    if (action.do === "bars" && action.command === "copy") {
      expect(action).toEqual({
        do: "bars",
        command: "copy",
        from: at(project(initialRequest).score, 16),
        to: { measure: "measure-17", number: 17 },
      });
      expect(request.caret).toEqual({ measure: "measure-17", onset: "1" });
      clipboard = { token: operation, count: 2 };
      return { reply: unchanged(intent), page: project(request) };
    }
    const kind = action.do === "undo" ? "undone" : action.do === "redo" ? "redone" : "edited";
    if (action.do === "edit") {
      expect(action.edits).toEqual([{ do: "changeFret", note: "note-16", stop: { fret: 9, string: 1 } }]);
    }
    if (action.do === "bars") {
      expect(action).toEqual({
        do: "bars",
        command: "paste",
        from: { measure: "measure-18", number: 18 },
        to: { measure: "measure-19", number: 19 },
        clipboard: clipboard?.token,
      });
      expect(request.caret).toEqual({ number: 18, onset: "first" });
    }
    revision = String(Number(revision) + 1);
    last = operation;
    cells = revision === "1" || action.do === "undo" ? altered : pasted;
    return {
      reply: { result: "done", operation, revision, change: { kind, transaction: "tx", notes: [], events: [] } },
      page: project(request),
    };
  });
  const read = vi.fn(async (_session: string, request: PageRequest) => project(request));
  const editor = new Editor({ open: async (_score, request) => project(request), read, submit });

  await editor.open("longGuitar");
  await go(editor, 16);
  await editor.perform(extend);
  expect(read).toHaveBeenLastCalledWith(
    "score-one",
    expect.objectContaining({ count: 16, caret: { number: 17, onset: "first" } }),
  );
  expect(now(editor).range).toEqual({
    kind: "bars",
    anchor: { measure: "measure-16", number: 16 },
    focus: { measure: "measure-17", number: 17 },
  });
  expect(submit).not.toHaveBeenCalled();
  // Stay on the same score and establish a non-initial caret before applying the range.
  await go(editor, 17);
  await editor.perform(nextBeat);
  await select(editor, 16, 17);
  const before = now(editor);
  await editor.bars("copy");
  expect(currentStop(now(editor))).toEqual(currentStop(before));
  expect(now(editor)).toMatchObject({
    range: before.range,
    barNotice: "Copied 2 bars.",
    page: { score: { revision: "0" }, canUndo: false },
  });

  await go(editor, 16);
  await editor.perform(nextBeat);
  await editor.perform(fret(9));
  expect(selectedNote(now(editor))).toMatchObject({ note: "note-16", stop: { fret: 9 } });
  await go(editor, 18);
  await select(editor, 19, 18);
  await editor.perform(fret(2));
  await editor.bars("paste");
  expect(now(editor)).toMatchObject({ typed: "2", barNotice: expect.stringContaining("finish the fret") });
  expect(submit).toHaveBeenCalledTimes(2);
  await editor.perform({ do: "eraseDigit" });
  await editor.bars("paste");
  expect(now(editor)).toMatchObject({ range: null, page: { score: { revision: "2" }, canUndo: true } });
  expect(music(editor, 16)).toEqual(altered[16]);
  expect(music(editor, 18)).toEqual(pasted[18]);
  expect(music(editor, 19)).toEqual(pasted[19]);

  await editor.perform({ do: "undo" });
  expect(now(editor).page.score.revision).toBe("3");
  expect(music(editor, 18)).toEqual([]);
  expect(now(editor).page.clipboard).toEqual(clipboard);
  await editor.perform({ do: "redo" });
  expect(now(editor).page.score.revision).toBe("4");
  expect(music(editor, 18)).toEqual(pasted[18]);
  expect(music(editor, 16)).toEqual(altered[16]);
});

test("an occupied range keeps the active beat on refusal and needs a fresh rendered decision to replace", async () => {
  const cells = { 2: [note(2, 5, "1")], 3: [note(3, 7, "0")] };
  const submit = vi.fn(
    async (intent: Intent, request: PageRequest): Promise<Submitted> => ({
      reply:
        intent.action.do === "bars" && intent.action.replace
          ? {
              result: "done",
              operation: intent.operation,
              revision: "1",
              change: { kind: "edited", notes: ["replaced"], events: ["fresh"], transaction: "tx" },
            }
          : occupied,
      page:
        intent.action.do === "bars" && intent.action.replace
          ? examplePage(request, { revision: "1", undo: true, last: intent.operation, clipboard: clip })
          : examplePage(request, { cells, clipboard: clip }),
    }),
  );
  const editor = new Editor({
    open: async (_score, request) => examplePage(request, { cells, clipboard: clip }),
    read: vi.fn(),
    submit,
  });
  await editor.open("guitar");
  await go(editor, 2);
  await editor.perform(nextBeat);
  await select(editor, 2, 3);

  const before = now(editor);
  expect(currentStop(before).onset).toBe("1");
  expect(before.selected).toBe("note-2");
  await editor.bars("paste");
  expect(now(editor).page.score).toBe(before.page.score);
  expect(now(editor).range).toBe(before.range);
  expect(now(editor).selected).toBe(before.selected);
  expect(currentStop(now(editor))).toBe(currentStop(before));
  const retired = decision(editor);
  await editor.resolveBars(false, retired);
  expect(now(editor)).toMatchObject({ barDecision: null, caret: before.caret, selected: "note-2" });

  await editor.bars("paste");
  const live = decision(editor);
  expect(live).toEqual(retired);
  expect(live).not.toBe(retired);
  expect(Object.isFrozen(live)).toBe(true);
  await editor.resolveBars(true, retired);
  expect(submit).toHaveBeenCalledTimes(2);
  await Promise.all([editor.resolveBars(true, live), editor.resolveBars(true, live)]);
  expect(submit).toHaveBeenCalledTimes(3);
  const calls = submit.mock.calls.map(([intent]) => intent);
  expect(calls.map(({ operation }) => operation)).toEqual([...new Set(calls.map(({ operation }) => operation))]);
  expect(calls[2]).toMatchObject({
    expected: "0",
    action: {
      do: "bars",
      command: "paste",
      from: { measure: "measure-2", number: 2 },
      to: { measure: "measure-3", number: 3 },
      clipboard: clip.token,
      replace: true,
    },
  });
  expect(now(editor)).toMatchObject({ page: { score: { revision: "1" } }, range: null, barDecision: null });
});

test("geometry names, limits, and decision authority remain bound to the displayed revision", async () => {
  const editor = new Editor({
    open: async (_score, request) => examplePage(request, { count: 65 }),
    read: async (_session, request) => examplePage(request, { revision: "1", count: 65 }),
    submit: vi.fn(),
  });
  await editor.open("longGuitar");
  const source = now(editor).page.score;
  await editor.selectBars({ measure: "invented", number: 1 }, at(source, 2), source);
  expect(now(editor).range).toBeNull();
  expect(now(editor).barNotice).toMatch(/selection changed/);
  await editor.perform({ do: "selectAllBars" });
  expect(now(editor).barNotice).toBe("Select up to 64 bars.");
  await go(editor, 16);
  await editor.perform(extend);
  expect(now(editor).page.score).toBe(source);
  expect(now(editor).range).toBeNull();
  expect(currentStop(now(editor)).number).toBe(16);

  await select(editor, 3, 4);
  await editor.bars("delete");
  const confirm = decision(editor);
  await editor.perform({ do: "view", view: "staff" });
  expect(now(editor)).toMatchObject({ view: "staff", range: { anchor: { number: 3 }, focus: { number: 4 } } });
  expect(now(editor).barDecision).toBe(confirm);
  await go(editor, 16);
  expect(now(editor).range).toBeNull();
  expect(now(editor).barDecision).toBeNull();
  await editor.resolveBars(true, confirm);
  expect(now(editor).page.score.revision).toBe("0");
});

test("a successful Copy retry uses the exact intent and request and releases the dependent Paste", async () => {
  let clipboard: Page["clipboard"] = clip;
  const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
    if (intent.action.do === "bars" && intent.action.command === "copy") {
      const first = clipboard?.token !== intent.operation;
      clipboard = { token: intent.operation, count: 1 };
      if (first) throw new Error("transport lost the copy reply");
      return { reply: unchanged(intent), page: examplePage(request, { clipboard }) };
    }
    expect(intent.action).toMatchObject({ command: "paste", clipboard: clipboard?.token });
    return { reply: unchanged(intent), page: examplePage(request, { clipboard }) };
  });
  const editor = new Editor({
    open: async (_score, request) => examplePage(request, { clipboard }),
    read: vi.fn(),
    submit,
  });
  await editor.open("guitar");
  await Promise.all([editor.bars("copy"), editor.bars("paste")]);
  const [first, retry, paste] = submit.mock.calls;
  expect(submit).toHaveBeenCalledTimes(3);
  expect(retry?.[0]).toBe(first?.[0]);
  expect(retry?.[1]).toBe(first?.[1]);
  expect(paste?.[0].operation).not.toBe(first?.[0].operation);
});

test.each(["refused", "retired"] as const)("a %s Copy cannot release a Paste queued behind it", async (failure) => {
  const submit = vi.fn(
    async (intent: Intent, request: PageRequest): Promise<Submitted> => ({
      reply:
        failure === "refused"
          ? {
              result: "refused",
              refusal: { reason: "invalidBarSelection", choices: [], message: "Invalid range." },
            }
          : unchanged(intent),
      page: examplePage(request, { clipboard: clip }),
    }),
  );
  const editor = new Editor({
    open: async (_score, request) => examplePage(request, { clipboard: clip }),
    read: vi.fn(),
    submit,
  });
  await editor.open("guitar");
  await Promise.all([editor.bars("copy"), editor.bars("paste")]);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(now(editor)).toMatchObject({
    page: { clipboard: clip },
    barNotice: "Copy or Cut those bars successfully before pasting.",
  });
});

test("a stale edit does a checked numbered refresh when the old caret was removed", async () => {
  const read = vi.fn(async (_session: string, request: PageRequest) => {
    if (request.caret && "measure" in request.caret) throw new CallError("unknownName", "The old bar is gone.");
    return examplePage(request, { revision: "1", clipboard: clip, undo: true });
  });
  const submit = vi.fn(
    async (_intent: Intent, request: PageRequest): Promise<Submitted> => ({
      reply: { result: "stale", current: "1" },
      page: examplePage(request, { revision: "1", clipboard: clip, undo: true }),
    }),
  );
  const editor = new Editor({ open: async (_score, request) => examplePage(request), read, submit });
  await editor.open("guitar");
  await go(editor, 5);
  await select(editor, 2);
  await editor.bars("clear");
  expect(read).toHaveBeenNthCalledWith(
    1,
    "score-one",
    expect.objectContaining({ caret: { measure: "measure-5", onset: "0" } }),
  );
  expect(read).toHaveBeenNthCalledWith(
    2,
    "score-one",
    expect.objectContaining({ caret: { number: 5, onset: "first" } }),
  );
  expect(now(editor)).toMatchObject({
    range: null,
    page: { canUndo: true, clipboard: clip, score: { revision: "1" } },
  });
  expect(currentStop(now(editor)).number).toBe(5);
  expect(now(editor).problem).toBeNull();
  expect(submit).toHaveBeenCalledTimes(1);
});

test.each([false, true])("a retired managed owner fences the old score (dirty=%s)", async (dirty) => {
  const close = async () => {
    throw new CallError("closedSession", "The score closed.");
  };
  const submit = vi.fn(close);
  const read = vi.fn(close);
  const project = vi.fn();
  const open = vi.fn(async (score: string, request: PageRequest) =>
    score === "guitar"
      ? { ...examplePage(request, { clipboard: clip }), project: { id: "1", dirty } }
      : examplePage(request, { session: "new-score" }),
  );
  const editor = new Editor({ open, read, submit, project });
  await editor.open("guitar");
  await select(editor, 2, 3);
  const { page: before } = now(editor);
  await editor.bars("paste");
  expect(now(editor)).toMatchObject({ range: null, page: { clipboard: null } });
  const { page } = now(editor);
  expect(page.score).toBe(before.score);
  expect(page).toMatchObject({ canUndo: before.canUndo, canRedo: before.canRedo, lastOperation: before.lastOperation });
  await editor.bars("copy");
  await editor.saveProject();
  expect(submit).toHaveBeenCalledTimes(1);
  expect(read).not.toHaveBeenCalled();
  expect(project).not.toHaveBeenCalled();
  if (dirty) {
    await expect(editor.open("piano")).rejects.toThrow("Save or Close");
    expect(now(editor).barNotice).toMatch(/project recovery/);
    expect(open).toHaveBeenCalledTimes(1);
  } else {
    await editor.open("piano");
    expect(now(editor).page.score.session).toBe("new-score");
    expect(open).toHaveBeenCalledTimes(2);
  }
});

test("writer uncertainty preserves the distinct recovery flow", async () => {
  const submit = vi.fn(async () => {
    throw new CallError("projectUncertain", "The writer result is uncertain.");
  });
  const read = vi.fn();
  const project = vi.fn(async (call: ProjectCall): Promise<ProjectResult> => {
    expect(call.action).toBe("leaveUncertain");
    return { kind: "opened", id: null, page: examplePage(initialRequest, { session: "recovery-scratch" }) };
  });
  const editor = new Editor({
    open: async (_score, request) => ({
      ...examplePage(request, { clipboard: clip }),
      project: { id: "1", dirty: true },
    }),
    read,
    submit,
    project,
  });
  await editor.open("guitar");
  await editor.bars("clear");
  expect(editor.project()).toMatchObject({ status: "uncertain", error: "The writer result is uncertain." });
  expect(now(editor).page.clipboard).toEqual(clip);
  await expect(editor.open("piano")).rejects.toThrow("Leave the project for recovery");
  expect(read).not.toHaveBeenCalled();
  await editor.leaveUncertainProject();
  expect(now(editor).page.score.session).toBe("recovery-scratch");
});

test("queued Backspace erases a pending digit first and otherwise clears exactly its displayed range", async () => {
  const submit = vi.fn(
    async (intent: Intent, request: PageRequest): Promise<Submitted> => ({
      reply: unchanged(intent),
      page: examplePage(request),
    }),
  );
  const editor = new Editor({ open: async (_score, request) => examplePage(request), read: vi.fn(), submit });
  await editor.open("guitar");
  await select(editor, 1, 2);
  const range = now(editor).range;
  await Promise.all([editor.perform(fret(2)), editor.perform({ do: "eraseDigit" })]);
  expect(now(editor)).toMatchObject({ typed: "", range });
  expect(submit).not.toHaveBeenCalled();
  await editor.perform({ do: "eraseDigit" });
  expect(submit).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({ action: { do: "bars", command: "clear", from: range?.anchor, to: range?.focus } }),
    expect.objectContaining({ caret: { number: 1, onset: "first" } }),
  );
});

test("a chosen insertion cannot submit after its drawing is retired while waiting for the bar queue", async () => {
  const submit = vi.fn();
  const editor = new Editor({ open: async (_score, request) => examplePage(request), read: vi.fn(), submit });
  await editor.open("guitar");
  await select(editor, 1, 2);
  const original = now(editor);
  let visible = true;
  const placed = vi.fn(() => visible);
  const attempted = editor.bars("insertAfter", { options: { count: 2, meter: { beats: 9, unit: 8 } }, placed });
  expect(placed).toHaveBeenCalledOnce();
  visible = false;
  await attempted;
  expect(placed).toHaveBeenCalledTimes(2);
  expect(submit).not.toHaveBeenCalled();
  expect(now(editor)).toMatchObject({
    page: original.page,
    range: original.range,
    barNotice: "The score or bar selection changed. Select the bars again.",
  });
});

test.each(["missing reply", "wrong caret"] as const)(
  "a confirmed insertion keeps its placement check after a %s",
  async (failure) => {
    let accepted: Intent | undefined;
    const submit = vi.fn(async (intent: Intent): Promise<Submitted> => {
      accepted = intent;
      return undefined as unknown as Submitted;
    });
    const placed = { number: 3, onset: "first" } as const;
    let focusReads = 0;
    const read = vi.fn(async (_session: string, request: PageRequest) => {
      if (!accepted) throw new Error("The insertion was never submitted.");
      const options = { revision: "1", last: accepted.operation, count: 34, undo: true };
      if (request.caret && "number" in request.caret && request.caret.number === placed.number) {
        focusReads += 1;
        if (focusReads === 1) {
          if (failure === "missing reply") throw new Error("The page did not return.");
          return examplePage({ ...request, caret: { number: 4, onset: "first" } }, options);
        }
      }
      return examplePage(request, options);
    });
    const editor = new Editor({ open: async (_score, request) => examplePage(request), read, submit });
    await editor.open("guitar");
    await select(editor, 1, 2);
    const originalCaret = currentStop(now(editor));
    await editor.bars("insertAfter", { options: { count: 2, meter: { beats: 9, unit: 8 } }, placed: () => true });
    expect(now(editor)).toMatchObject({
      range: null,
      barNotice: locateInserted,
      page: { score: { revision: "1", measureCount: 34 }, lastOperation: accepted?.operation },
    });
    expect(currentStop(now(editor))).toEqual(originalCaret);
    expect(read).toHaveBeenLastCalledWith("score-one", expect.objectContaining({ caret: placed }));
    expect(focusReads).toBe(1);
    expect(submit).toHaveBeenCalledOnce();
    await expect(editor.open("piano")).rejects.toThrow("Check the previous bar action");

    await editor.perform({ do: "confirm" });
    expect(focusReads).toBe(2);
    expect(read).toHaveBeenCalledTimes(3);
    expect(submit).toHaveBeenCalledOnce();
    expect(now(editor)).toMatchObject({ range: null, page: { score: { revision: "1", measureCount: 34 } } });
    expect(currentStop(now(editor))).toMatchObject({ number: 3, onset: "0" });
    await editor.open("piano");
  },
);

test("a newer checked page wins when the score advances during insertion placement recovery", async () => {
  let accepted: Intent | undefined;
  const submit = vi.fn(async (intent: Intent): Promise<Submitted> => {
    accepted = intent;
    return undefined as unknown as Submitted;
  });
  const read = vi.fn(async (_session: string, request: PageRequest) => {
    if (!accepted) throw new Error("The insertion was never submitted.");
    if (request.caret && "number" in request.caret && request.caret.number === 3) {
      return examplePage(request, {
        revision: "2",
        last: "competing-edit",
        count: 33,
        undo: true,
        cells: { 1: [note(1, 7, "0")] },
      });
    }
    return examplePage(request, { revision: "1", last: accepted.operation, count: 34, undo: true });
  });
  const editor = new Editor({ open: async (_score, request) => examplePage(request), read, submit });
  await editor.open("guitar");
  await select(editor, 1, 2);
  const originalCaret = currentStop(now(editor));
  await editor.bars("insertAfter", { options: { count: 2, meter: { beats: 9, unit: 8 } }, placed: () => true });
  expect(now(editor)).toMatchObject({
    range: null,
    barNotice: "The score changed after insertion. Review the current bars.",
    page: { score: { revision: "2", measureCount: 33 }, lastOperation: "competing-edit" },
  });
  expect(currentStop(now(editor))).toMatchObject({ measure: originalCaret.measure, onset: originalCaret.onset });
  expect(music(editor, 1)).toMatchObject([{ kind: "notes", notes: [{ stop: { fret: 7 } }] }]);
  expect(submit).toHaveBeenCalledOnce();
  await editor.open("piano");
});

test.each(["projectUncertain", "closedSession", "sessionUnavailable"] as const)(
  "a confirmed insertion exposes %s from its placement read",
  async (reason) => {
    let accepted: Intent | undefined;
    let focusReads = 0;
    const target = { number: 2, onset: "first" } as const;
    const unavailable = "Use Window Recovery to close the detached score, or check again when it is available.";
    const submit = vi.fn(async (intent: Intent): Promise<Submitted> => {
      accepted = intent;
      return undefined as unknown as Submitted;
    });
    const read = vi.fn(async (_session: string, request: PageRequest) => {
      if (!accepted) throw new Error("The insertion was never submitted.");
      if (request.caret && "number" in request.caret && request.caret.number === target.number && ++focusReads === 1) {
        throw new CallError(reason, unavailable);
      }
      return {
        ...examplePage(request, { revision: "1", last: accepted.operation, count: 34, undo: true }),
        project: { id: "1", dirty: true },
      };
    });
    const project = vi.fn(async (call: ProjectCall): Promise<ProjectResult> => {
      expect(call.action).toBe("leaveUncertain");
      return { kind: "opened", id: null, page: examplePage(initialRequest, { session: "recovery-scratch" }) };
    });
    const editor = new Editor({
      open: async (_score, request) => ({ ...examplePage(request), project: { id: "1", dirty: false } }),
      read,
      submit,
      project,
    });
    await editor.open("guitar");
    const before = currentStop(now(editor));
    await editor.bars("insertAfter", { options: { count: 2, meter: { beats: 9, unit: 8 } }, placed: () => true });
    expect(now(editor).page).toMatchObject({
      score: { revision: "1", measureCount: 34 },
      project: { id: "1", dirty: true },
      lastOperation: accepted?.operation,
    });
    expect(currentStop(now(editor))).toEqual(before);
    if (reason === "projectUncertain") {
      expect(editor.project()).toMatchObject({ status: "uncertain", error: unavailable });
      await editor.leaveUncertainProject();
      expect(project).toHaveBeenCalledOnce();
      expect(now(editor).page.score.session).toBe("recovery-scratch");
    } else if (reason === "closedSession") {
      expect(now(editor).barNotice).toMatch(/Restart Too Loud to check project recovery/);
      await editor.perform({ do: "confirm" });
      expect(focusReads).toBe(1);
      expect(project).not.toHaveBeenCalled();
    } else {
      expect(now(editor).barNotice).toContain(unavailable);
      expect(now(editor).barNotice).toContain(locateInserted);
      expect(editor.project().status).not.toBe("uncertain");
      await editor.perform({ do: "confirm" });
      expect(focusReads).toBe(2);
      expect(read).toHaveBeenCalledTimes(3);
      expect(read).toHaveBeenLastCalledWith("score-one", expect.objectContaining({ caret: target }));
      expect(currentStop(now(editor))).toMatchObject({ number: target.number, onset: "0" });
      expect(now(editor).page).toMatchObject({
        score: { revision: "1", measureCount: 34 },
        project: { id: "1", dirty: true },
        lastOperation: accepted?.operation,
      });
      expect(project).not.toHaveBeenCalled();
    }
    expect(submit).toHaveBeenCalledOnce();
  },
);

test("a pending insertion placement check cannot multiply and retains late writer uncertainty", async () => {
  vi.useFakeTimers();
  try {
    let accepted: Intent | undefined;
    let rejectFocus: (error: Error) => void = () => {
      throw new Error("The focused read did not start.");
    };
    const submit = vi.fn(async (intent: Intent): Promise<Submitted> => {
      accepted = intent;
      return undefined as unknown as Submitted;
    });
    const read = vi.fn(async (_session: string, request: PageRequest) => {
      if (!accepted) throw new Error("The insertion was never submitted.");
      if (request.caret && "number" in request.caret && request.caret.number === 2) {
        return new Promise<Page>((_resolve, reject) => {
          rejectFocus = reject;
        });
      }
      return examplePage(request, { revision: "1", last: accepted.operation, count: 34, undo: true });
    });
    const editor = new Editor({ open: async (_score, request) => examplePage(request), read, submit });
    await editor.open("guitar");
    const pending = editor.bars("insertAfter", {
      options: { count: 2, meter: { beats: 9, unit: 8 } },
      placed: () => true,
    });
    await vi.advanceTimersByTimeAsync(5_001);
    await pending;
    await editor.perform({ do: "confirm" });
    expect(read).toHaveBeenCalledTimes(2);
    expect(now(editor)).toMatchObject({
      barNotice: locateInserted,
      page: { score: { revision: "1", measureCount: 34 } },
    });
    rejectFocus(new CallError("projectUncertain", "A later storage check found writer uncertainty."));
    await vi.advanceTimersByTimeAsync(0);
    await editor.perform({ do: "confirm" });
    expect(editor.project()).toMatchObject({
      status: "uncertain",
      error: "A later storage check found writer uncertainty.",
    });
    expect(read).toHaveBeenCalledTimes(2);
    expect(submit).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

test.each([
  "no reply",
  "late page",
  "live storage failure",
  "old-document storage failure",
  "closed storage failure",
] as const)("Escape leaves a confirmed insertion usable with %s", async (outcome) => {
  vi.useFakeTimers();
  try {
    let accepted: Intent | undefined;
    let arrived = false;
    let deliverPage = () => {};
    let deliverError = () => {};
    let finishSave: () => void = () => {
      throw new Error("Save did not start.");
    };
    const closed = outcome === "closed storage failure";
    const liveFailure = outcome === "live storage failure";
    const projectPage = (request: PageRequest, options?: Parameters<typeof examplePage>[1]): Page => ({
      ...examplePage(request, options),
      tabbed: true,
      scratchDirty: false,
    });
    const read = vi.fn(async (_session: string, request: PageRequest) => {
      if (!accepted) throw new Error("The insertion was never submitted.");
      const options = { revision: "1", last: accepted.operation, count: 34, undo: true };
      if (request.caret && "number" in request.caret && request.caret.number === 2) {
        return new Promise<Page>((resolve, reject) => {
          arrived = true;
          deliverPage = () => resolve(projectPage(request, options));
          deliverError = () => reject(new CallError("projectUncertain", "The original project needs recovery."));
        });
      }
      return projectPage(request, options);
    });
    const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
      if (intent.action.do === "bars") {
        accepted = intent;
        return undefined as unknown as Submitted;
      }
      expect(intent).toMatchObject({ expected: "1", action: { do: "edit" } });
      return {
        reply: {
          result: "done",
          revision: "2",
          operation: intent.operation,
          change: { kind: "edited", notes: ["note-1"], events: ["event-1"], transaction: "tx" },
        },
        page: projectPage(request, {
          revision: "2",
          count: 34,
          last: intent.operation,
          cells: { 1: [note(1, 5, "0")] },
        }),
      };
    });
    const project = vi.fn(async (call: ProjectCall): Promise<ProjectResult> => {
      if (call.action === "closeProject") return { kind: "closed", session: call.session };
      expect(call).toMatchObject({ action: "save", revision: "2" });
      if (liveFailure) {
        await new Promise<void>((resolve) => {
          finishSave = resolve;
        });
      }
      return { kind: "saved", project: { id: "1", dirty: false }, version: "a".repeat(48) };
    });
    const editor = new Editor(
      {
        open: async (score, request) =>
          projectPage(request, { session: score === "guitar" ? "score-one" : "score-two" }),
        read,
        submit,
        project,
      },
      undefined,
      closed ? { activationOf: () => 1, opened: vi.fn(), existing: vi.fn() } : undefined,
    );
    await editor.open("guitar");
    const pending = editor.bars("insertAfter", {
      options: { count: 2, meter: { beats: 9, unit: 8 } },
      placed: () => true,
    });
    await vi.advanceTimersByTimeAsync(outcome === "late page" ? 0 : 5_001);
    expect(arrived).toBe(true);
    expect(editor.documentCloseBlock()).toMatch(/Wait for|Check the previous bar action/);
    await editor.perform({ do: "cancel" });
    await pending;
    expect(editor.documentCloseBlock()).toBeNull();
    expect(now(editor).page.score).toMatchObject({ revision: "1", measureCount: 34 });
    expect(currentStop(now(editor))).toMatchObject({ number: 1 });
    await editor.perform(fret(5));
    expect(now(editor).page.score).toMatchObject({ revision: "2", measureCount: 34 });
    expect(selectedNote(now(editor))).toMatchObject({ stop: { fret: 5 } });
    const saving = editor.saveProject();
    if (liveFailure) {
      await vi.advanceTimersByTimeAsync(0);
      deliverError();
      await vi.advanceTimersByTimeAsync(0);
      finishSave();
    }
    await saving;
    await editor.idle();
    expect(project).toHaveBeenCalledOnce();
    if (outcome === "old-document storage failure") await editor.open("piano");
    if (closed) await editor.closeDocument(false, false, false);

    const current = now(editor).page;
    if (outcome === "late page") deliverPage();
    if (!liveFailure && outcome.endsWith("storage failure")) deliverError();
    await vi.advanceTimersByTimeAsync(0);
    await editor.idle();
    expect(now(editor).page).toBe(current);
    if (liveFailure) {
      expect(editor.project()).toMatchObject({ status: "uncertain", error: "The original project needs recovery." });
    } else {
      expect(editor.project().status).toBe("ready");
    }
    expect(submit.mock.calls.map(([intent]) => intent.action.do)).toEqual(["bars", "edit"]);
    expect(read).toHaveBeenCalledTimes(2);
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

test("Escape keeps an unchecked explicit insertion fenced", async () => {
  const submit = vi.fn(async (): Promise<Submitted> => undefined as unknown as Submitted);
  const read = vi.fn(async (_session: string, request: PageRequest) => examplePage(request));
  const editor = new Editor({ open: async (_score, request) => examplePage(request), read, submit });
  await editor.open("guitar");
  await editor.bars("insertAfter", { options: { count: 2, meter: { beats: 9, unit: 8 } }, placed: () => true });
  await editor.perform({ do: "cancel" });
  expect(now(editor)).toMatchObject({
    barNotice: "The bar result is still unknown. Press Enter to retry the same action.",
    page: { score: { revision: "0", measureCount: 32 } },
  });
  expect(editor.documentCloseBlock()).toMatch(/Check the previous bar action/);
  expect(submit).toHaveBeenCalledOnce();
});

test("a same-revision read cannot retire a timed-out write, and a checked late receipt releases the fence", async () => {
  vi.useFakeTimers();
  try {
    let revision = "0";
    let last: string | undefined;
    const pending: (() => void)[] = [];
    const read = vi.fn(async (_session: string, request: PageRequest) =>
      examplePage(request, { revision, ...(last ? { last } : {}) }),
    );
    const submit = vi.fn(
      (intent: Intent, request: PageRequest): Promise<Submitted> =>
        new Promise((resolve) =>
          pending.push(() => {
            revision = "1";
            last = intent.operation;
            resolve({
              reply: {
                result: "done",
                revision,
                operation: intent.operation,
                change: { kind: "edited", notes: [], events: [], transaction: "tx" },
              },
              page: examplePage(request, { revision, last }),
            });
          }),
        ),
    );
    const open = vi.fn(async (_score, request) => examplePage(request));
    const project = vi.fn();
    const editor = new Editor({ open, read, submit, project });
    await editor.open("guitar");
    void editor.bars("insertAfter");
    await vi.advanceTimersByTimeAsync(15_001);
    expect(now(editor).problem?.kind).toBe("lost");
    await editor.perform({ do: "cancel" });
    expect(read).toHaveBeenCalledTimes(1);
    expect(now(editor).barNotice).toMatch(/Enter to retry the same action/);
    expect(submit).toHaveBeenCalledTimes(3);
    await editor.bars("copy");
    await editor.saveProject();
    await expect(editor.open("piano")).rejects.toThrow("Check the previous bar action");
    expect(submit).toHaveBeenCalledTimes(3);
    expect(project).not.toHaveBeenCalled();
    expect(open).toHaveBeenCalledTimes(1);
    pending[0]?.();
    expect(now(editor).page.score.revision).toBe("0");
    // This Enter retires the fence using the checked result and cannot enter a note.
    await editor.perform({ do: "confirm" });
    expect(now(editor).page.score.revision).toBe("1");
    expect(submit).toHaveBeenCalledTimes(3);
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

test("only explicit retry can resolve a timed-out Copy that leaves the revision unchanged", async () => {
  vi.useFakeTimers();
  try {
    let clipboard: Page["clipboard"] = clip;
    const late: ((failure?: Error) => void)[] = [];
    const submit = vi.fn((intent: Intent, request: PageRequest): Promise<Submitted> => {
      const answer = (): Submitted => ({
        reply: unchanged(intent),
        page: examplePage(request, { clipboard: { token: intent.operation, count: 1 } }),
      });
      if (late.length < 3) {
        return new Promise((resolve, reject) => late.push((error) => (error ? reject(error) : resolve(answer()))));
      }
      clipboard = { token: intent.operation, count: 1 };
      return Promise.resolve(answer());
    });
    const read = vi.fn(async (_session: string, request: PageRequest) => examplePage(request, { clipboard }));
    const editor = new Editor({ open: async (_score, request) => examplePage(request, { clipboard }), read, submit });
    await editor.open("guitar");
    void editor.bars("copy");
    await vi.advanceTimersByTimeAsync(15_001);
    await editor.perform({ do: "cancel" });
    expect(now(editor).page.clipboard).toEqual(clip);
    await editor.bars("cut");
    expect(submit).toHaveBeenCalledTimes(3);

    await editor.perform({ do: "confirm" });
    expect(submit).toHaveBeenCalledTimes(4);
    const first = submit.mock.calls[0];
    for (const [intent, request] of submit.mock.calls) {
      expect(intent).toBe(first?.[0]);
      expect(request).toBe(first?.[1]);
    }
    const originalToken = first?.[0].operation;
    expect(now(editor)).toMatchObject({ barNotice: "Copied 1 bar.", page: { clipboard: { token: originalToken } } });

    await editor.bars("copy");
    expect(submit).toHaveBeenCalledTimes(5);
    expect(now(editor).page.clipboard?.token).not.toBe(originalToken);
    late[0]?.();
    late[1]?.(new Error("late transport rejection"));
    late[2]?.();
    await vi.advanceTimersByTimeAsync(0);
    expect(now(editor).page.clipboard).toEqual(clipboard);
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

describe.skipIf(process.env.TOO_LOUD_SKIP_RUST_BARS === "1")("real Rust session", () => {
  test("copies across the 16–17 window boundary, retains source names, and restores the new destination on Redo", async () => {
    const rust = startRust();
    try {
      const submit = vi.fn(rust.submit);
      const editor = new Editor({ ...rust, submit });
      await editor.open("longGuitar");
      await go(editor, 16);
      await editor.perform(extend);
      await select(editor, 18, 19);
      await editor.bars("clear");
      expect(now(editor).page.score.revision).toBe("2");
      expect(music(editor, 18)).toEqual([]);
      expect(music(editor, 19)).toEqual([]);

      await go(editor, 16);
      await select(editor, 16, 17);
      const source = music(editor, 16);
      const adjacent = music(editor, 17);
      await editor.bars("copy");
      const clipboard = now(editor).page.clipboard;
      expect(clipboard).toMatchObject({ token: expect.stringMatching(/^[0-9a-f]{32}$/), count: 2 });
      expect(now(editor).page.score.revision).toBe("2");
      expect(now(editor).range).toMatchObject({ anchor: { number: 16 }, focus: { number: 17 } });

      await go(editor, 16);
      await editor.perform(nextBeat);
      await editor.perform(nextBeat);
      expect(selectedNote(now(editor))).toMatchObject({ stop: { string: 1, fret: 2 } });
      const edited = selectedNote(now(editor))?.note;
      await editor.perform(fret(9));
      expect(now(editor).page.score.revision).toBe("3");
      expect(selectedNote(now(editor))).toMatchObject({ note: edited, stop: { string: 1, fret: 9 } });
      const afterEdit = music(editor, 16);

      await go(editor, 18);
      await select(editor, 18, 19);
      await editor.perform(fret(2));
      await editor.bars("paste");
      expect(now(editor)).toMatchObject({ typed: "2", page: { score: { revision: "3" } } });
      await editor.perform({ do: "eraseDigit" });
      await editor.bars("paste");
      expect(now(editor)).toMatchObject({ range: null, page: { clipboard, score: { revision: "4" } } });
      expect(currentStop(now(editor))).toMatchObject({ number: 18, onset: "0" });

      const destination = music(editor, 18);
      const nextDestination = music(editor, 19);
      const musicalCells = (cells: readonly Cell[]) =>
        cells.flatMap((cell) =>
          cell.kind === "notes"
            ? [[cell.onset, cell.value, cell.notes.map((note) => note.stop)]]
            : cell.kind === "rest"
              ? [[cell.onset, cell.value]]
              : [],
        );
      const identities = (cells: readonly Cell[]) =>
        cells.flatMap((cell) =>
          cell.kind === "notes"
            ? [cell.event, ...cell.notes.map((note) => note.note)]
            : cell.kind === "rest"
              ? [cell.event]
              : [],
        );
      expect(musicalCells(destination)).toEqual(musicalCells(source));
      expect(musicalCells(nextDestination)).toEqual(musicalCells(adjacent));
      expect(identities(destination).some((name) => identities(source).includes(name))).toBe(false);
      expect(identities(nextDestination).some((name) => identities(adjacent).includes(name))).toBe(false);
      expect(music(editor, 16)).toEqual(afterEdit);
      expect(music(editor, 17)).toEqual(adjacent);

      await editor.perform({ do: "undo" });
      expect(now(editor)).toMatchObject({ page: { clipboard, canRedo: true, score: { revision: "5" } } });
      expect(music(editor, 18)).toEqual([]);
      expect(music(editor, 19)).toEqual([]);
      await editor.perform({ do: "redo" });
      expect(now(editor)).toMatchObject({ page: { clipboard, canRedo: false, score: { revision: "6" } } });
      expect(music(editor, 18)).toEqual(destination);
      expect(music(editor, 19)).toEqual(nextDestination);
      expect(music(editor, 16)).toEqual(afterEdit);
    } finally {
      rust.end();
    }
  });
});

test("numbered navigation enters a pending fret only when it moves, then rejects the old drawing", async () => {
  const submitted = vi.fn(
    async (intent: Intent, request: PageRequest): Promise<Submitted> => ({
      reply: {
        result: "done",
        revision: "1",
        operation: intent.operation,
        change: { kind: "edited", transaction: "tx", notes: ["note-1"], events: ["event-1"] },
      },
      page: examplePage(request, {
        revision: "1",
        last: intent.operation,
        cells: { 1: [note(1, 2, "0")] },
        undo: true,
      }),
    }),
  );
  const editor = new Editor({
    open: async (_score, request) => examplePage(request),
    read: vi.fn(),
    submit: submitted,
  });
  await editor.open("guitar");
  const source = now(editor).page.score;
  await editor.perform(fret(2));
  await go(editor, 1);
  expect(now(editor).typed).toBe("2");
  expect(submitted).not.toHaveBeenCalled();
  await go(editor, 2);
  expect(now(editor)).toMatchObject({ typed: "", page: { score: { revision: "1" } } });
  expect(currentStop(now(editor)).number).toBe(2);

  await Promise.all([editor.goToMeasure(at(source, 1), source), editor.perform(fret(9))]);
  expect(currentStop(now(editor)).number).toBe(2);
  expect(now(editor).barNotice).toMatch(/selection changed/);
  expect(submitted).toHaveBeenCalledOnce();
});

test("Save keeps both stacks and the session clipboard, and reopening uses a fresh score", async () => {
  const cells = { 2: [note(2, 5, "1")] };
  const editor = new Editor({
    open: async (_score, request) => examplePage(request, { cells, clipboard: clip, undo: true, redo: true }),
    read: vi.fn(),
    submit: vi.fn(),
    project: vi.fn(async (call: ProjectCall): Promise<ProjectResult> => {
      if (call.action === "save") {
        return { kind: "saved", project: { id: "1", dirty: false }, version: "a".repeat(48) };
      }
      if (call.action === "open" && call.id === "1") {
        return {
          kind: "opened",
          id: "1",
          page: {
            ...examplePage(initialRequest, { session: "reopened", cells: { 2: [note(2, 5, "1", "-fresh")] } }),
            project: { id: "1", dirty: false },
          },
        };
      }
      throw new Error("Unexpected project call");
    }),
  });
  await editor.open("guitar");
  await select(editor, 2);
  const old = now(editor).page;
  await editor.saveProject();
  expect(now(editor)).toMatchObject({
    range: { anchor: { number: 2 } },
    page: { score: old.score, clipboard: clip, canUndo: true, canRedo: true, project: { id: "1", dirty: false } },
  });
  await editor.openProject("1");
  expect(now(editor)).toMatchObject({
    range: null,
    page: { score: { session: "reopened", revision: "0" }, canUndo: false, canRedo: false },
  });
  expect(now(editor).page).not.toHaveProperty("clipboard");
  expect(music(editor, 2)).toEqual([note(2, 5, "1", "-fresh")]);
  await editor.selectBars(at(old.score, 2), at(old.score, 2), old.score);
  expect(now(editor).range).toBeNull();
});

test.skipIf(process.env.TOO_LOUD_SKIP_RUST_BARS === "1")(
  "an open fingering question refuses bar shortcuts without a delayed replay",
  async () => {
    const rust = startRust();
    try {
      const submit = vi.fn(rust.submit);
      const editor = new Editor({ ...rust, submit });
      await editor.open("guitar");
      await editor.perform(fret(5));
      await editor.perform(nextBeat);
      await editor.perform({ do: "view", view: "staff" });
      await editor.perform({ do: "letter", letter: "C" });
      const question = now(editor).problem;
      expect(question?.kind).toBe("choose");
      const count = submit.mock.calls.length;
      await editor.bars("copy");
      await editor.bars("insertBefore");
      expect(now(editor).problem).toBe(question);
      expect(now(editor).waiting).toBe(0);
      expect(now(editor).barNotice).toMatch(/current score question/);
      await editor.perform({ do: "cancel" });
      expect(submit).toHaveBeenCalledTimes(count);
      expect(now(editor).page.clipboard).toBeUndefined();
    } finally {
      rust.end();
    }
  },
);

test.skipIf(process.env.TOO_LOUD_SKIP_RUST_BARS === "1")(
  "real occupied paste refuses at a noninitial beat and cancellation leaves both measures",
  async () => {
    const rust = startRust();
    try {
      const submit = vi.fn(rust.submit);
      const editor = new Editor({ ...rust, submit });
      await editor.open("guitar");
      await editor.perform(fret(5));
      await editor.bars("copy");
      const source = music(editor, 1);
      await go(editor, 2);
      await editor.perform(nextBeat);
      await editor.perform(fret(7));
      await select(editor, 2);
      const before = now(editor);
      const destination = music(editor, 2);
      await editor.bars("paste");
      expect(currentStop(now(editor))).toMatchObject({ number: 2, onset: "1" });
      expect(now(editor).selected).toBe(before.selected);
      expect(now(editor).page.score).toBe(before.page.score);
      expect(now(editor).page.clipboard).toEqual(before.page.clipboard);
      expect(decision(editor)).toMatchObject({
        command: "paste",
        message: expect.stringContaining("Confirm replacement"),
      });
      await editor.resolveBars(false, decision(editor));
      expect(now(editor).range).toBe(before.range);
      expect(now(editor).page.score.revision).toBe("2");
      expect(now(editor).barDecision).toBeNull();
      expect(music(editor, 1)).toEqual(source);
      expect(music(editor, 2)).toEqual(destination);
      expect(submit).toHaveBeenCalledTimes(4);
    } finally {
      rust.end();
    }
  },
);

test.skipIf(process.env.TOO_LOUD_SKIP_RUST_BARS === "1")(
  "queued Undo follows a committed mutation and skips a locally refused or unconfirmed delete",
  async () => {
    const rust = startRust();
    try {
      const submit = vi.fn(rust.submit);
      const editor = new Editor({ ...rust, submit });
      await editor.open("guitar");
      await editor.perform(fret(5));
      await editor.perform({ do: "selectAllBars" });
      await Promise.all([editor.bars("delete"), editor.perform({ do: "undo" })]);
      expect(submit).toHaveBeenCalledOnce();
      expect(now(editor)).toMatchObject({
        barNotice: "Keep at least one bar in the score.",
        page: { score: { revision: "1" } },
      });
      expect(selectedNote(now(editor))).toMatchObject({ stop: { fret: 5 } });

      await select(editor, 2);
      await Promise.all([editor.bars("delete"), editor.perform({ do: "undo" })]);
      expect(submit).toHaveBeenCalledOnce();
      const prompt = decision(editor);
      expect(prompt.command).toBe("delete");
      await editor.resolveBars(false, prompt);

      await Promise.all([editor.bars("insertAfter"), editor.perform({ do: "undo" })]);
      expect(submit.mock.calls.slice(1).map(([intent]) => intent.action.do)).toEqual(["bars", "undo"]);
      expect(now(editor).page.score).toMatchObject({ measureCount: 8, revision: "3" });
      expect(music(editor, 1)[0]).toMatchObject({ kind: "notes", notes: [{ stop: { fret: 5 } }] });

      await Promise.all([editor.bars("copy"), editor.perform({ do: "undo" })]);
      expect(submit.mock.calls.slice(3).map(([intent]) => intent.action.do)).toEqual(["bars", "undo"]);
      expect(now(editor).page.score.revision).toBe("4");
      expect(music(editor, 1)).toEqual([]);
    } finally {
      rust.end();
    }
  },
);

test("recovery caps retained requests when no transport call ever settles", async () => {
  vi.useFakeTimers();
  try {
    const read = vi.fn(() => new Promise<Page>(() => {}));
    const submit = vi.fn((_intent: Intent, _request: PageRequest) => new Promise<Submitted>(() => {}));
    const editor = new Editor({ open: async (_score, request) => examplePage(request), read, submit });
    await editor.open("guitar");
    void editor.bars("insertAfter");
    await vi.advanceTimersByTimeAsync(15_001);
    const cancel = editor.perform({ do: "cancel" });
    await vi.advanceTimersByTimeAsync(5_001);
    await cancel;
    expect(read).toHaveBeenCalledOnce();
    expect(submit).toHaveBeenCalledTimes(3);

    const retry = editor.perform({ do: "confirm" });
    await vi.advanceTimersByTimeAsync(5_001);
    await retry;
    await editor.perform({ do: "confirm" });
    await editor.bars("cut");
    expect(read).toHaveBeenCalledOnce();
    expect(submit).toHaveBeenCalledTimes(4);
    const first = submit.mock.calls[0];
    for (const [intent, request] of submit.mock.calls) {
      expect(intent).toBe(first?.[0]);
      expect(request).toBe(first?.[1]);
    }
    expect(now(editor).page.score.revision).toBe("0");
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

test("a lost occupied Paste refusal can offer a bound replacement after the exact retry", async () => {
  const cells = { 2: [note(2, 5, "1")], 3: [note(3, 7, "0")] };
  let first = true;
  const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
    if (first) {
      first = false;
      throw new Error("transport lost the occupied Paste refusal");
    }
    if (intent.action.do === "bars" && intent.action.replace) {
      return {
        reply: {
          result: "done",
          revision: "1",
          operation: intent.operation,
          change: { kind: "edited", notes: [], events: [], transaction: "tx" },
        },
        page: examplePage(request, { revision: "1", clipboard: clip, last: intent.operation }),
      };
    }
    return { reply: occupied, page: examplePage(request, { cells, clipboard: clip }) };
  });
  const read = vi.fn(async (_session: string, request: PageRequest) =>
    examplePage(request, { cells, clipboard: clip }),
  );
  const editor = new Editor({
    open: async (_score, request) => examplePage(request, { cells, clipboard: clip }),
    read,
    submit,
  });
  await editor.open("guitar");
  await go(editor, 2);
  await editor.perform(nextBeat);
  await select(editor, 2, 3);

  const before = now(editor);
  await editor.bars("paste");
  expect(submit).toHaveBeenCalledTimes(2);
  expect(read).not.toHaveBeenCalled();
  expect(submit.mock.calls[1]?.[0]).toBe(submit.mock.calls[0]?.[0]);
  expect(submit.mock.calls[1]?.[1]).toBe(submit.mock.calls[0]?.[1]);
  expect(now(editor).page.score).toBe(before.page.score);
  expect(now(editor).range).toBe(before.range);
  expect(currentStop(now(editor)).onset).toBe("1");
  expect(now(editor).selected).toBe("note-2");

  await editor.resolveBars(true, decision(editor));
  const [replacement] = submit.mock.calls[2] ?? [];
  expect(replacement?.operation).not.toBe(submit.mock.calls[0]?.[0].operation);
  expect(replacement).toMatchObject({
    expected: "0",
    action: {
      do: "bars",
      command: "paste",
      replace: true,
      clipboard: clip.token,
      from: { measure: "measure-2", number: 2 },
      to: { measure: "measure-3", number: 3 },
    },
  });
  expect(now(editor)).toMatchObject({ barDecision: null, page: { score: { revision: "1" } } });
});

test("a definitive ordinary retry refusal permits a subsequent unrelated note edit", async () => {
  const refusal = {
    result: "refused",
    refusal: { reason: "emptyRange", message: "There are no notes in these bars.", choices: [] },
  } as const;
  let first = true;
  const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
    if (intent.action.do === "bars") {
      if (first) {
        first = false;
        throw new Error("response was lost");
      }
      return { reply: refusal, page: examplePage(request) };
    }
    expect(intent.action).toMatchObject({ do: "edit", edits: [{ do: "insertFret", stop: { fret: 5 } }] });
    return {
      reply: {
        result: "done",
        revision: "1",
        operation: intent.operation,
        change: { kind: "edited", notes: ["note-1"], events: ["event-1"], transaction: "tx" },
      },
      page: examplePage(request, { revision: "1", cells: { 1: [note(1, 5, "0")] }, last: intent.operation }),
    };
  });
  const read = vi.fn(async (_session: string, request: PageRequest) => examplePage(request));
  const editor = new Editor({ open: async (_score, request) => examplePage(request), read, submit });
  await editor.open("guitar");
  await editor.bars("clear");
  expect(now(editor)).toMatchObject({
    barNotice: refusal.refusal.message,
    barDecision: null,
    page: { score: { revision: "0" } },
  });
  await editor.perform(fret(5));
  expect(selectedNote(now(editor))).toMatchObject({ stop: { fret: 5 } });
  expect(submit.mock.calls.map(([intent]) => intent.action.do)).toEqual(["bars", "bars", "edit"]);
  expect(submit.mock.calls[1]?.[0]).toBe(submit.mock.calls[0]?.[0]);
  expect(read).not.toHaveBeenCalled();
});

test.each(["refused", "accepted"] as const)(
  "a retry refusal cannot settle a still-live request whose late answer is %s",
  async (lateResult) => {
    vi.useFakeTimers();
    try {
      let release: () => void = () => {
        throw new Error("First submit never started");
      };
      let first = true;
      let revision = "0";
      const example = (request: PageRequest) => examplePage(request, { clipboard: clip, revision });
      const submit = vi.fn((intent: Intent, request: PageRequest): Promise<Submitted> => {
        if (first) {
          first = false;
          return new Promise((resolve) => {
            release = () =>
              resolve(
                lateResult === "refused"
                  ? { reply: occupied, page: example(request) }
                  : {
                      reply: {
                        result: "done",
                        revision: "1",
                        operation: intent.operation,
                        change: {
                          kind: "edited",
                          notes: [],
                          events: [],
                          transaction: "tx",
                        },
                      },
                      page: examplePage(request, { revision: "1", clipboard: clip, last: intent.operation }),
                    },
              );
          });
        }
        return Promise.resolve({ reply: occupied, page: example(request) });
      });
      const read = vi.fn(async (_session: string, request: PageRequest) => example(request));
      const editor = new Editor({ open: async (_score, request) => example(request), read, submit });
      await editor.open("guitar");
      await select(editor, 1, 2);
      const paste = editor.bars("paste");
      await vi.advanceTimersByTimeAsync(5_001);
      await paste;

      expect(submit).toHaveBeenCalledTimes(2);
      expect(now(editor)).toMatchObject({ barDecision: null, page: { score: { revision: "0" } } });
      await editor.bars("clear");
      expect(submit).toHaveBeenCalledTimes(2);
      release();
      await vi.advanceTimersByTimeAsync(0);
      expect(now(editor).barDecision).toBeNull();

      // A late answer is evidence only. A settled refusal needs a checked
      // exact retry, and contradictory acceptance still requires a fresh read.
      await editor.perform({ do: "confirm" });
      expect(submit).toHaveBeenCalledTimes(3);
      for (const [intent, request] of submit.mock.calls) {
        expect(intent).toBe(submit.mock.calls[0]?.[0]);
        expect(request).toBe(submit.mock.calls[0]?.[1]);
      }
      if (lateResult === "refused") {
        expect(decision(editor).command).toBe("paste");
      } else {
        expect(now(editor).barDecision).toBeNull();
        revision = "1";
        await editor.bars("clear");
        expect(now(editor).page.score.revision).toBe("1");
        expect(submit).toHaveBeenCalledTimes(3);
      }
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  },
);

test("a malformed bar answer and an inconclusive read keep the original action fenced", async () => {
  const submit = vi.fn(
    async (intent: Intent, request: PageRequest): Promise<Submitted> =>
      ({
        reply: { result: "done", revision: "1", operation: intent.operation },
        page: examplePage(request, { revision: "1", last: intent.operation }),
      }) as Submitted,
  );
  const read = vi.fn(async (_session: string, request: PageRequest) => examplePage(request));
  const editor = new Editor({ open: async (_score, request) => examplePage(request), read, submit });
  await editor.open("guitar");
  const before = now(editor).page.score;
  await editor.bars("insertAfter");
  expect(now(editor).page.score).toBe(before);
  expect(now(editor).barNotice).toMatch(/result is still unknown/);
  expect(read).toHaveBeenCalledOnce();
  await editor.bars("copy");
  await expect(editor.open("piano")).rejects.toThrow("Check the previous bar action");
  expect(submit).toHaveBeenCalledOnce();
  expect(now(editor).page.score).toBe(before);
});

test.skipIf(process.env.TOO_LOUD_SKIP_RUST_BARS === "1")(
  "an applied Insert with a missing answer is recovered in one checked read and permits Open",
  async () => {
    const rust = startRust();
    try {
      const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
        await rust.submit(intent, request);
        return undefined as unknown as Submitted;
      });
      const read = vi.fn(rust.read);
      const editor = new Editor({ ...rust, submit, read });
      await editor.open("guitar");
      const session = now(editor).page.score.session;

      await editor.bars("insertAfter");
      expect(submit).toHaveBeenCalledOnce();
      expect(read).toHaveBeenCalledExactlyOnceWith(
        session,
        expect.objectContaining({ caret: { measure: expect.any(String), onset: "0" } }),
      );
      expect(now(editor).page.score).toMatchObject({ session, revision: "1", measureCount: 9 });
      await editor.open("piano");
      expect(now(editor).score).toBe("piano");
      expect(now(editor).page.score.session).not.toBe(session);
    } finally {
      rust.end();
    }
  },
);
