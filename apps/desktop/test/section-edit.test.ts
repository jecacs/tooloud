import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { currentCell, currentStop, Editor, selectedNote } from "../src/editor/editor.ts";
import { CallError } from "../src/session/port.ts";
import type { BarPoint, Intent, Page, PageRequest, Submitted } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

function state(editor: Editor) {
  const state = editor.state();
  if (!state) throw new Error("The score did not open.");
  return state;
}

function draft(editor: Editor) {
  const basis = editor.beginSection(state(editor));
  if (!basis) throw new Error("The section draft did not open.");
  return basis;
}

async function setSectionAtCaret(editor: Editor, label: string) {
  const basis = draft(editor);
  expect(await editor.applySection(basis, label)).toEqual({ kind: "applied" });
  expect(editor.finishSection(basis)).toBe(true);
  return basis.at;
}

async function duo(editor: Editor) {
  await editor.open("guitarDuo");
  const other = state(editor).page.score.parts[1]?.staves[0]?.staff;
  if (!other) throw new Error("Missing second guitar.");
  expect(await editor.selectTrack(other, state(editor).page.score)).toBe(true);
  await editor.perform({ do: "goto", bar: 2 });
  await editor.perform({ do: "time", by: 1 });
  expect(currentStop(state(editor))).toMatchObject({ number: 2, beat: "2", event: null });
}

test("a printed section opens its full label at bar 2 while a note stays selected at bar 1", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  const label = "The complete second section name";
  await duo(editor);
  const bar2 = await setSectionAtCaret(editor, label);
  await editor.perform({ do: "goto", bar: 1 });
  const before = state(editor);
  const position = currentStop(before);
  expect(position.number).toBe(1);
  expect(before.selected).not.toBeNull();
  submit.mockClear();

  const printed = editor.beginSection(before, bar2);
  expect(printed).toMatchObject({ at: bar2, label });
  if (!printed) throw new Error("The printed section draft did not open.");
  expect(submit).not.toHaveBeenCalled();
  expect(await editor.applySection(printed, "Bridge")).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(submit).toHaveBeenCalledWith(
    {
      session: before.page.score.session,
      expected: before.page.score.revision,
      operation: expect.any(String),
      action: { do: "edit", edits: [{ do: "setSection", at: bar2, label: "Bridge" }] },
    },
    expect.objectContaining({
      staff: before.page.staff,
      voice: before.page.voice,
      caret: { measure: position.measure, onset: position.onset },
    }),
  );
  expect(
    state(editor)
      .page.score.measures.slice(0, 2)
      .map(({ section }) => section),
  ).toEqual([undefined, "Bridge"]);
  expect(currentStop(state(editor))).toEqual(position);
  expect(state(editor).selected).toBe(before.selected);
  expect(editor.finishSection(printed)).toBe(true);
});

test("renaming a printed section preserves the selected string in a unison chord", async () => {
  const editor = new Editor(rust);
  await duo(editor);
  const bar2 = await setSectionAtCaret(editor, "Verse");
  await editor.perform({ do: "goto", bar: 1 });
  await editor.perform({ do: "line", by: -1 });
  await editor.perform({ do: "digit", digit: 5 });
  const before = state(editor);
  const chord = currentCell(before);
  if (chord.kind !== "notes") throw new Error("Missing the unison chord at bar 1.");
  expect(chord.notes.map(({ midi }) => midi)).toEqual([64, 64]);
  const selected = selectedNote(before);
  expect(selected).toMatchObject({ stop: { string: 2, fret: 5 } });

  const basis = editor.beginSection(before, bar2);
  if (!basis) throw new Error("The printed section draft did not open.");
  expect(await editor.applySection(basis, "Chorus")).toEqual({ kind: "applied" });
  expect(editor.finishSection(basis)).toBe(true);
  const after = state(editor);
  expect(after.page.score.measures[1]?.section).toBe("Chorus");
  expect(currentStop(after)).toEqual(currentStop(before));
  expect(currentCell(after)).toEqual(chord);
  expect(selectedNote(after)).toEqual(selected);
  expect(after.string).toBe(2);
});

test("equal labels on both guitars stay distinct through cancel, removal, Undo and Redo", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await duo(editor);
  const bar2 = await setSectionAtCaret(editor, "Verse");
  await editor.perform({ do: "goto", bar: 1 });
  await setSectionAtCaret(editor, "Verse");
  const score = state(editor).page.score;
  const firstStaff = score.parts[0]?.staves[0]?.staff;
  if (!firstStaff) throw new Error("Missing first guitar.");
  expect(await editor.selectTrack(firstStaff, score)).toBe(true);
  await editor.perform({ do: "view", view: "staff" });
  const before = state(editor);
  const originalStop = currentStop(before);
  expect(originalStop.number).toBe(1);
  expect(before.selected).not.toBeNull();
  submit.mockClear();

  const cancel = editor.beginSection(before, bar2);
  if (!cancel) throw new Error("The printed section draft did not open.");
  expect(cancel).toMatchObject({ at: bar2, label: "Verse" });
  expect(editor.finishSection(cancel)).toBe(true);
  expect(state(editor).page).toBe(before.page);
  expect(submit).not.toHaveBeenCalled();

  const point = { ...bar2 };
  const removal = editor.beginSection(state(editor), point);
  if (!removal) throw new Error("The printed section draft did not reopen.");
  point.number = 1;
  expect(await editor.applySection(removal, "")).toEqual({ kind: "applied" });
  expect(editor.finishSection(removal)).toBe(true);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(submit.mock.calls[0]?.[0].action).toEqual({
    do: "edit",
    edits: [{ do: "setSection", at: bar2, label: "" }],
  });
  const labels = () =>
    state(editor)
      .page.score.measures.slice(0, 2)
      .map(({ section }) => section);
  expect(labels()).toEqual(["Verse", undefined]);
  expect(currentStop(state(editor))).toEqual(originalStop);
  expect(state(editor)).toMatchObject({
    selected: before.selected,
    view: "staff",
    page: { staff: firstStaff, voice: before.page.voice },
  });
  await editor.perform({ do: "undo" });
  expect(labels()).toEqual(["Verse", "Verse"]);
  await editor.perform({ do: "redo" });
  expect(labels()).toEqual(["Verse", undefined]);
});

test("printed targets must be existing marks in the current window and state", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await duo(editor);
  const bar2 = await setSectionAtCaret(editor, "Verse");
  await editor.perform({ do: "goto", bar: 17 });
  const bar17 = await setSectionAtCaret(editor, "Ending");
  await editor.perform({ do: "goto", bar: 1 });
  const before = state(editor);
  const first = currentStop(before);
  submit.mockClear();

  for (const point of [
    bar17,
    { measure: first.measure, number: 1 },
    { measure: first.measure, number: 2 },
    { ...bar2, number: 1 },
    { ...bar2, number: NaN },
    { ...bar2, measure: "" },
    null as unknown as BarPoint,
  ]) {
    expect(editor.beginSection(before, point)).toBeNull();
  }
  await editor.perform({ do: "time", by: 1 });
  expect(editor.beginSection(before, bar2)).toBeNull();
  expect(editor.sectionAvailable()).toBe(true);
  expect(submit).not.toHaveBeenCalled();

  await editor.open("guitarDuo");
  expect(editor.beginSection(state(editor), bar2)).toBeNull();
  expect(editor.sectionAvailable()).toBe(true);
  expect(submit).not.toHaveBeenCalled();
});

type Head = Page["score"]["measures"][number];

function changeHead(page: Page, number: number, change: (head: Head) => Head): Page {
  const measures = page.score.measures.map((head) => (head.number === number ? change(head) : head));
  return { ...page, score: { ...page.score, measures } };
}

function changeFirstFret(page: Page, part: number): Page {
  const changed = structuredClone(page);
  const voice = changed.score.parts[part]?.staves[0]?.bars[0]?.voices[0];
  const cell = voice?.cells.find((candidate) => candidate.kind === "notes");
  const stop = cell?.notes[0]?.stop;
  if (!stop) throw new Error("Missing the first fretted note at bar 1.");
  Object.assign(stop, { fret: stop.fret + 1 });
  return changed;
}

test.each([
  ["missing label", (page: Page) => changeHead(page, 2, ({ section, ...head }) => head)],
  ["unrelated mark", (page: Page) => changeHead(page, 1, (head) => ({ ...head, section: "Another section" }))],
  ["renumbered target", (page: Page) => changeHead(page, 2, (head) => ({ ...head, number: 3 }))],
  ["changed fret on another guitar", (page: Page) => changeFirstFret(page, 0)],
  ["changed fret of the selected tone", (page: Page) => changeFirstFret(page, 1)],
  [
    "caret moved to the target",
    (page: Page) => ({ ...page, caret: page.stops.findIndex(({ number }) => number === 2) }),
  ],
] as const)("a section reply with %s still requires Check", async (_problem, alter) => {
  let contradict = false;
  const submit = vi.fn(async (intent: Intent, request: PageRequest) => {
    const result = await rust.submit(intent, request);
    return contradict ? { ...result, page: alter(result.page) } : result;
  });
  const read = vi.fn(async (...args: Parameters<RustPort["read"]>) => {
    const page = await rust.read(...args);
    return contradict ? alter(page) : page;
  });
  const editor = new Editor({ ...rust, submit, read });
  await duo(editor);
  const bar2 = await setSectionAtCaret(editor, "Verse");
  await editor.perform({ do: "goto", bar: 1 });
  const before = state(editor);
  const basis = editor.beginSection(before, bar2);
  if (!basis) throw new Error("The printed section draft did not open.");
  submit.mockClear();
  read.mockClear();
  contradict = true;

  expect(await editor.applySection(basis, "Chorus")).toMatchObject({ kind: "uncertain" });
  expect(submit).toHaveBeenCalledTimes(2);
  expect(read).toHaveBeenCalledTimes(1);
  expect(state(editor).page).toBe(before.page);
  expect(await editor.applySection(basis, "Different text")).toMatchObject({ kind: "uncertain" });
  expect(editor.finishSection(basis)).toBe(false);
  await expect(editor.open("guitar")).rejects.toThrow("section marker");
  expect(submit).toHaveBeenCalledTimes(2);

  contradict = false;
  expect(await editor.checkSection(basis)).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(3);
  const first = submit.mock.calls[0];
  if (!first) throw new Error("The original edit was not submitted.");
  for (const retry of submit.mock.calls.slice(1)) {
    expect(retry[0]).toBe(first[0]);
    expect(retry[1]).toBe(first[1]);
  }
  expect(state(editor).page.score.revision).toBe(String(BigInt(basis.revision) + 1n));
  expect(
    state(editor)
      .page.score.measures.slice(0, 2)
      .map(({ section }) => section),
  ).toEqual([undefined, "Chorus"]);
  expect(state(editor).page.score.parts).toEqual(before.page.score.parts);
  expect(currentStop(state(editor))).toEqual(currentStop(before));
  expect(state(editor).selected).toBe(before.selected);
  expect(editor.finishSection(basis)).toBe(true);
});

test("a draft stays with its revision and original measure when a bar is inserted before it", async () => {
  const sent: Intent[] = [];
  let insertion: Submitted["reply"] | undefined;
  const submit = async (intent: Intent, request: PageRequest) => {
    sent.push(intent);
    if (sent.length === 1) {
      const current = draftBasis.at;
      const inserted = await rust.submit(
        {
          ...intent,
          operation: "00000000000000000000000000000001",
          action: { do: "bars", command: "insertBefore", from: current, to: current },
        },
        request,
      );
      insertion = inserted.reply;
    }
    return rust.submit(intent, request);
  };
  const editor = new Editor({ ...rust, submit });
  await duo(editor);
  const draftBasis = draft(editor);
  expect(draftBasis.at.number).toBe(2);
  expect(draftBasis.revision).toBe("1");

  expect(await editor.applySection(draftBasis, "Verse")).toMatchObject({ kind: "conflict" });
  expect(insertion).toMatchObject({ result: "done", revision: "2" });
  expect(sent).toHaveLength(1);
  expect(state(editor).page.score.measures.find(({ measure }) => measure === draftBasis.at.measure)).toMatchObject({
    number: 3,
  });
  expect(
    state(editor)
      .page.score.measures.map(({ section }) => section)
      .filter(Boolean),
  ).toEqual([]);
  expect(await editor.applySection(draftBasis, "Verse")).toMatchObject({ kind: "conflict" });
  expect(sent).toHaveLength(1);
  expect(editor.finishSection(draftBasis)).toBe(true);

  await editor.perform({ do: "goto", bar: 2 });
  const next = draft(editor);
  expect(next.at.measure).not.toBe(draftBasis.at.measure);
  expect(next.at.number).toBe(2);
  expect(await editor.applySection(draftBasis, "Wrong")).toMatchObject({ kind: "refused" });
  expect(await editor.applySection(next, "Verse")).toEqual({ kind: "applied" });
  expect(state(editor).page.score.measures.find(({ number }) => number === 2)?.section).toBe("Verse");
  expect(
    state(editor).page.score.measures.find(({ measure }) => measure === draftBasis.at.measure)?.section,
  ).toBeUndefined();
  expect(editor.finishSection(next)).toBe(true);
});

test("a mismatched bar address and invalid label cannot use the draft or create an edit", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await duo(editor);
  const original = state(editor);
  const basis = draft(editor);
  const forged = { ...basis, at: { ...basis.at, number: 1 } };
  expect(await editor.applySection(forged, "Verse")).toMatchObject({ kind: "refused" });
  expect(await editor.applySection(basis, "🎸".repeat(33))).toMatchObject({ kind: "refused" });
  expect(await editor.applySection(basis, "")).toMatchObject({ kind: "refused" });
  expect(submit).not.toHaveBeenCalled();
  expect(editor.finishSection(basis)).toBe(true);

  // The strict session command also checks the ID-number pair independently of the editor.
  const stop = currentStop(original);
  const refused = await rust.submit(
    {
      session: basis.session,
      expected: basis.revision,
      operation: "00000000000000000000000000000001",
      action: { do: "edit", edits: [{ do: "setSection", at: forged.at, label: "Verse" }] },
    },
    {
      first: 1,
      count: 16,
      step: original.step,
      staff: original.page.staff,
      voice: original.page.voice,
      caret: { measure: stop.measure, onset: stop.onset },
    },
  );
  expect(refused).toMatchObject({
    reply: { result: "refused", refusal: { reason: "invalidBarSelection" } },
    page: { score: { revision: basis.revision }, canUndo: false },
  });
  expect(refused.page.score.measures.map(({ section }) => section).filter(Boolean)).toEqual([]);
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

test("only Check can consume the late receipt for the exact submitted label and caret", async () => {
  const first = deferred<Submitted>();
  const second = deferred<Submitted>();
  const pending = [first, second];
  const submit = vi.fn(
    (intent: Intent, request: PageRequest) => pending.shift()?.promise ?? rust.submit(intent, request),
  );
  const editor = new Editor({ ...rust, submit });
  await duo(editor);
  const original = state(editor);
  const position = currentStop(original);
  const basis = draft(editor);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const applying = editor.applySection(basis, "Verse");
    await vi.advanceTimersByTimeAsync(10_001);
    expect(await applying).toMatchObject({ kind: "uncertain" });
    expect(submit).toHaveBeenCalledTimes(2);
    const firstCall = submit.mock.calls[0];
    const secondCall = submit.mock.calls[1];
    if (!firstCall || !secondCall) throw new Error("Missing same-operation retry.");
    expect(secondCall[0]).toBe(firstCall[0]);
    expect(secondCall[1]).toBe(firstCall[1]);
    expect(firstCall[0].action).toEqual({ do: "edit", edits: [{ do: "setSection", at: basis.at, label: "Verse" }] });
    expect(firstCall[1].caret).toEqual({ measure: position.measure, onset: position.onset });

    expect(editor.finishSection(basis)).toBe(false);
    expect(await editor.applySection(basis, "Replacement")).toMatchObject({ kind: "uncertain" });
    await expect(editor.open("guitar")).rejects.toThrow("section marker");
    expect(submit).toHaveBeenCalledTimes(2);

    first.resolve(await rust.submit(...firstCall));
    await vi.advanceTimersByTimeAsync(0);
    expect(state(editor).page).toBe(original.page);
    expect(await editor.checkSection(basis)).toEqual({ kind: "applied" });
    expect(submit).toHaveBeenCalledTimes(2);
    expect(currentStop(state(editor))).toEqual(position);
    expect(state(editor).page.staff).toBe(original.page.staff);
    expect(state(editor).view).toBe(original.view);
    expect(state(editor).page.score.measures.find(({ number }) => number === 2)?.section).toBe("Verse");
    expect(editor.finishSection(basis)).toBe(true);
    await editor.open("guitar");
    second.reject(new CallError("closedSession", "The earlier score closed."));
    await vi.advanceTimersByTimeAsync(0);
    expect(state(editor).page.score.session).not.toBe(basis.session);
    expect(editor.sectionAvailable()).toBe(true);
  } finally {
    vi.useRealTimers();
  }
});
