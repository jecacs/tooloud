import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { currentCell, currentStop, Editor, selectedNote, techniqueEdit, vibratoGesture } from "../src/editor/editor.ts";
import { CallError } from "../src/session/port.ts";
import { type Intent, type Page, type PageRequest, PROJECT_REPLY_MS, type Submitted } from "../src/session/protocol.ts";
import { deferred, enterFret, state } from "./guitar-test.ts";
import { type RustPort, startRust } from "./rust.ts";

const rise = [
  [0, 0],
  [50, 4],
  [100, 4],
] as const;
const earlier = [
  [0, 0],
  [25, 4],
  [100, 4],
] as const;
const placed = () => true;
let rust: RustPort;

beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

function draft(editor: Editor) {
  const basis = editor.beginBend(state(editor), placed);
  if (!basis) throw new Error("Missing bend draft.");
  return basis;
}

async function chord(editor: Editor) {
  await editor.open("guitar");
  await enterFret(editor, 3);
  await editor.perform({ do: "line", by: -1 });
  await enterFret(editor, 8);
  await editor.perform({ do: "line", by: 1 });
  return state(editor);
}

function tones(editor: Editor) {
  const cell = currentCell(state(editor));
  if (cell.kind !== "notes") throw new Error("Missing notes at the caret.");
  return cell.notes;
}

test("a draft makes no edit, rejects unplayable targets and commits only the chosen unison", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  expect(editor.beginBend(state(editor), placed)).toBeNull();
  await enterFret(editor, 0);
  expect(editor.beginBend(state(editor), placed)).toBeNull();

  const before = await chord(editor);
  const original = tones(editor);
  const [picked, sibling] = original;
  expect(original.map(({ stop, midi }) => [stop?.string, stop?.fret, midi])).toEqual([
    [1, 3, 67],
    [2, 8, 67],
  ]);
  submit.mockClear();
  expect(editor.beginBend(before, () => false)).toBeNull();
  const basis = draft(editor);
  expect(basis).toMatchObject({ note: picked?.note, bend: undefined });
  expect(editor.documentBlock("switch")?.message).toContain("bend");
  expect(editor.documentBlock("close")?.message).toContain("bend");
  await editor.perform({ do: "undo" });
  expect(state(editor).page).toBe(before.page);
  expect(await editor.applyBend(basis, "off", placed)).toMatchObject({ kind: "refused" });
  expect(
    await editor.applyBend(
      basis,
      [
        [0, 0],
        [100, 0],
      ],
      placed,
    ),
  ).toMatchObject({ kind: "refused" });
  expect(submit).not.toHaveBeenCalled();

  expect(await editor.applyBend(basis, rise, placed)).toEqual({ kind: "applied" });
  expect(editor.finishBend(basis)).toBe(true);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(tones(editor)).toEqual([{ ...picked, bend: rise }, sibling]);
  expect(currentStop(state(editor))).toEqual(currentStop(before));
  expect(techniqueEdit(state(editor), "accent")).toBeNull();
  expect(vibratoGesture(state(editor), "slight")).toBeNull();

  await editor.perform({ do: "view", view: "staff" });
  const marked = draft(editor);
  expect(marked.bend).toEqual(rise);
  expect(await editor.applyBend(marked, rise, placed)).toMatchObject({ kind: "refused" });
  expect(await editor.applyBend(marked, earlier, placed)).toEqual({ kind: "applied" });
  expect(editor.finishBend(marked)).toBe(true);
  expect(tones(editor)).toEqual([{ ...picked, bend: earlier }, sibling]);
  await editor.perform({ do: "undo" });
  expect(selectedNote(state(editor))?.bend).toEqual(rise);
  await editor.perform({ do: "redo" });
  expect(selectedNote(state(editor))?.bend).toEqual(earlier);

  const clear = draft(editor);
  expect(await editor.applyBend(clear, "off", placed)).toEqual({ kind: "applied" });
  expect(editor.finishBend(clear)).toBe(true);
  expect(tones(editor)).toEqual(original);
});

test("a queued bend with stale placement never obtains an operation", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  const before = await chord(editor);
  submit.mockClear();
  const basis = draft(editor);
  let live = true;
  const applying = editor.applyBend(basis, rise, () => live);
  live = false;
  expect(await applying).toMatchObject({ kind: "conflict" });
  expect(submit).not.toHaveBeenCalled();
  expect(state(editor).page).toBe(before.page);
  expect(editor.finishBend(basis)).toBe(true);
});

function changeFirstTone(page: Page, edit: (tone: Record<string, unknown>) => void): Page {
  const changed = structuredClone(page);
  const cells = changed.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells;
  const cell = cells?.find(({ kind }) => kind === "notes");
  const tone = cell?.kind === "notes" ? cell.notes[0] : undefined;
  if (!tone) throw new Error("Missing stopped tone.");
  edit(tone as unknown as Record<string, unknown>);
  return changed;
}

test.each([
  [
    "a valid shape with different timing",
    (tone: Record<string, unknown>) => {
      tone.bend = earlier;
    },
  ],
  [
    "a corrupt shape",
    (tone: Record<string, unknown>) => {
      tone.bend = null;
    },
  ],
  [
    "changed spelling",
    (tone: Record<string, unknown>) => {
      tone.written = { step: "F", alteration: 2, octave: 5 };
    },
  ],
])("a receipt with %s keeps the original edit recoverable", async (_reason, change) => {
  let contradict = false;
  const submit = vi.fn(async (intent: Intent, request: PageRequest) => {
    const answer = await rust.submit(intent, request);
    return contradict ? { ...answer, page: changeFirstTone(answer.page, change) } : answer;
  });
  const read = async (...args: Parameters<RustPort["read"]>) => {
    const page = await rust.read(...args);
    return contradict ? changeFirstTone(page, change) : page;
  };
  const editor = new Editor({ ...rust, submit, read });
  const before = await chord(editor);
  submit.mockClear();
  const basis = draft(editor);
  contradict = true;
  expect(await editor.applyBend(basis, rise, placed)).toMatchObject({ kind: "uncertain" });
  expect(state(editor).page).toBe(before.page);
  expect(editor.finishBend(basis)).toBe(false);
  expect(await editor.applyBend(basis, earlier, placed)).toMatchObject({ kind: "uncertain" });
  expect(submit).toHaveBeenCalledTimes(2);
  contradict = false;
  expect(await editor.checkBend(basis)).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(3);
  expect(submit.mock.calls[2]?.[0]).toBe(submit.mock.calls[0]?.[0]);
  expect(selectedNote(state(editor))?.bend).toEqual(rise);
  expect(editor.finishBend(basis)).toBe(true);
});

test("Check consumes a late reply with the immutable original points and retires other callbacks", async () => {
  const late = deferred<Submitted>();
  const other = deferred<Submitted>();
  const answers: Promise<Submitted>[] = [];
  const submit = vi.fn((intent: Intent, request: PageRequest) => answers.shift() ?? rust.submit(intent, request));
  const editor = new Editor({ ...rust, submit });
  const before = await chord(editor);
  const basis = draft(editor);
  submit.mockClear();
  answers.push(late.promise, other.promise);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const points = rise.map(([time, height]) => [time, height] as [number, number]);
    const applying = editor.applyBend(basis, points, placed);
    points[1] = [15, 4];
    points.push([99, 2]);
    await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS * 2 + 1);
    expect(await applying).toMatchObject({ kind: "uncertain" });
    expect(submit).toHaveBeenCalledTimes(2);
    const first = submit.mock.calls[0];
    const retry = submit.mock.calls[1];
    if (!first || !retry) throw new Error("Missing the original intent and retry.");
    expect(retry[0]).toBe(first[0]);
    expect(retry[1]).toBe(first[1]);
    expect(first[0].action).toEqual({ do: "edit", edits: [{ do: "setBend", note: basis.note, bend: rise }] });
    const firstEdit = first[0].action.do === "edit" ? first[0].action.edits[0] : undefined;
    expect(firstEdit?.do === "setBend" && firstEdit.bend !== "off" && Object.isFrozen(firstEdit.bend[1])).toBe(true);

    late.resolve(await rust.submit(...first));
    await vi.advanceTimersByTimeAsync(0);
    expect(state(editor).page).toBe(before.page);
    expect(await editor.checkBend(basis)).toEqual({ kind: "applied" });
    expect(submit).toHaveBeenCalledTimes(2);
    expect(editor.finishBend(basis)).toBe(true);
    await editor.open("guitar");
    other.reject(new CallError("closedSession", "The earlier score closed."));
    await vi.advanceTimersByTimeAsync(0);
    expect(state(editor).page.score.session).not.toBe(basis.session);
    expect(editor.project().status).toBe("ready");
  } finally {
    vi.useRealTimers();
  }
});

test("an immediate badCall refuses a bend and lets the musician cancel or correct it", async () => {
  const submit = vi.fn(rust.submit);
  const read = vi.fn(rust.read);
  const editor = new Editor({ ...rust, submit, read });
  const before = await chord(editor);
  const original = tones(editor);
  const basis = draft(editor);
  submit.mockClear();
  read.mockClear();
  const rejected = new CallError("badCall", "The host rejected the edit payload.");
  submit.mockRejectedValueOnce(rejected);

  expect(await editor.applyBend(basis, rise, placed)).toMatchObject({
    kind: "refused",
    message: expect.stringMatching(/bend/i),
  });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(read).not.toHaveBeenCalled();
  expect(state(editor).page).toBe(before.page);
  expect(tones(editor)).toEqual(original);
  expect(await editor.checkBend(basis)).toMatchObject({ kind: "refused", message: "There is no edit to check." });
  expect(submit).toHaveBeenCalledTimes(1);

  submit.mockRejectedValueOnce(rejected);
  expect(await editor.applyBend(basis, earlier, placed)).toMatchObject({ kind: "refused" });
  expect(submit.mock.calls[1]?.[0].operation).not.toBe(submit.mock.calls[0]?.[0].operation);
  expect(state(editor).page).toBe(before.page);
  expect(editor.finishBend(basis)).toBe(true);
  expect(editor.documentBlock("switch")).toBeNull();
  expect(editor.documentBlock("close")).toBeNull();
});

test("badCall after a timeout preserves one original operation for Check and its late success", async () => {
  const late = deferred<Submitted>();
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  const before = await chord(editor);
  const original = tones(editor);
  const basis = draft(editor);
  submit.mockClear();
  const rejected = new CallError("badCall", "The host rejected this delivery.");
  submit.mockReturnValueOnce(late.promise).mockRejectedValueOnce(rejected).mockRejectedValueOnce(rejected);

  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const applying = editor.applyBend(basis, rise, placed);
    await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS + 1);
    expect(await applying).toMatchObject({ kind: "uncertain" });
    expect(await editor.checkBend(basis)).toMatchObject({ kind: "uncertain" });
    expect(editor.finishBend(basis)).toBe(false);
    expect(editor.documentBlock("switch")?.message).toContain("bend");
    expect(editor.documentBlock("close")?.message).toContain("bend");
    expect(await editor.applyBend(basis, earlier, placed)).toMatchObject({ kind: "uncertain" });
    expect(state(editor).page).toBe(before.page);
    expect(submit).toHaveBeenCalledTimes(3);

    const sent = submit.mock.calls[0];
    if (!sent) throw new Error("Missing the initial edit.");
    for (const [intent, page] of submit.mock.calls.slice(1)) {
      expect(intent).toBe(sent[0]);
      expect(page).toBe(sent[1]);
    }
    late.resolve(await rust.submit(...sent));
    await vi.advanceTimersByTimeAsync(0);
    expect(state(editor).page).toBe(before.page);

    expect(await editor.checkBend(basis)).toEqual({ kind: "applied" });
    expect(submit).toHaveBeenCalledTimes(3);
    expect(editor.finishBend(basis)).toBe(true);
    expect(state(editor).page.score.revision).toBe(String(BigInt(basis.revision) + 1n));
    expect(state(editor).page.lastOperation).toBe(sent[0].operation);
    expect(selectedNote(state(editor))?.bend).toEqual(rise);
    await editor.perform({ do: "undo" });
    expect(tones(editor)).toEqual(original);
  } finally {
    vi.useRealTimers();
  }
});

test.each([
  [
    "a lost response",
    (_answer: Submitted): Submitted => {
      throw new Error("The accepted operation lost its reply.");
    },
  ],
  [
    "a malformed response",
    (answer: Submitted) => ({
      ...answer,
      page: changeFirstTone(answer.page, (tone) => {
        tone.bend = null;
      }),
    }),
  ],
])("badCall on retry and Check after %s stays uncertain with no pending callbacks", async (_reason, delivery) => {
  const submit = vi.fn(rust.submit);
  const read = vi.fn(rust.read);
  const editor = new Editor({ ...rust, submit, read });
  const before = await chord(editor);
  const basis = draft(editor);
  submit.mockClear();
  read.mockResolvedValue(before.page);
  const rejected = new CallError("badCall", "The host rejected this delivery.");
  submit.mockImplementationOnce(async (...args) => delivery(await rust.submit(...args)));
  submit.mockRejectedValue(rejected);

  expect(await editor.applyBend(basis, rise, placed)).toMatchObject({ kind: "uncertain" });
  expect(await editor.checkBend(basis)).toMatchObject({ kind: "uncertain" });
  expect(editor.finishBend(basis)).toBe(false);
  expect(state(editor).page).toBe(before.page);
  expect(submit).toHaveBeenCalledTimes(3);

  read.mockImplementation(rust.read);
  expect(await editor.checkBend(basis)).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(4);
  const first = submit.mock.calls[0];
  if (!first) throw new Error("Missing the accepted operation.");
  for (const [intent, page] of submit.mock.calls.slice(1)) {
    expect(intent).toBe(first[0]);
    expect(page).toBe(first[1]);
  }
  expect(editor.finishBend(basis)).toBe(true);
  expect(state(editor).page.score.revision).toBe(String(BigInt(basis.revision) + 1n));
  expect(state(editor).page.lastOperation).toBe(first[0].operation);
  expect(selectedNote(state(editor))?.bend).toEqual(rise);
});

test.each([
  ["a fret that sounds another pitch", { stop: { string: 1, fret: 4 } }],
  [
    "a fret past the neck",
    { stop: { string: 1, fret: 23 }, midi: 87, sounding: { step: "D", alteration: 1, octave: 6 } },
  ],
  ["a sounding pitch that disagrees with MIDI", { sounding: { step: "A", alteration: 0, octave: 4 } }],
] as const)("Bend refuses %s even without a diagnostic string", async (_reason, change) => {
  const submit = vi.fn(async (intent: Intent, request: PageRequest) => {
    const answer = await rust.submit(intent, request);
    return { ...answer, page: changeFirstTone(answer.page, (tone) => Object.assign(tone, change)) };
  });
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  await enterFret(editor, 3);

  expect(selectedNote(state(editor))).toMatchObject({ diagnostics: [], ...change });
  expect(editor.bendAvailable()).toBe(false);
  expect(editor.beginBend(state(editor), placed)).toBeNull();
  expect(submit).toHaveBeenCalledTimes(1);
});

test("Check resolves a timed-out bend once every delivery has returned badCall", async () => {
  const started = deferred<void>();
  const late = deferred<Submitted>();
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  const before = await chord(editor);
  const basis = draft(editor);
  submit.mockClear();
  const rejected = new CallError("badCall", "The host rejected the edit payload.");
  submit
    .mockImplementationOnce(() => {
      started.resolve();
      return late.promise;
    })
    .mockRejectedValue(rejected);

  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const applying = editor.applyBend(basis, rise, placed);
    await started.promise;
    await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS + 1);
    expect(await applying).toMatchObject({ kind: "uncertain" });
    expect(editor.finishBend(basis)).toBe(false);
    expect(submit).toHaveBeenCalledTimes(2);
    expect(submit.mock.calls[1]?.[0]).toBe(submit.mock.calls[0]?.[0]);
    expect(state(editor).page).toBe(before.page);

    late.reject(rejected);
    await vi.advanceTimersByTimeAsync(0);
    expect(await editor.checkBend(basis)).toMatchObject({ kind: "refused" });
    expect(submit).toHaveBeenCalledTimes(2);
    expect(state(editor).page).toBe(before.page);
    expect(editor.finishBend(basis)).toBe(true);
    expect(editor.documentBlock("switch")).toBeNull();
    expect(editor.documentBlock("close")).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});
