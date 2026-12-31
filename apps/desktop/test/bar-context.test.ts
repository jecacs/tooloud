import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  type BarContextKind,
  barContextEligible,
  barContextMeterChoices,
  currentBar,
  currentStop,
  Editor,
  pitchAtCaret,
  selectedNote,
  tieGesture,
} from "../src/editor/editor.ts";
import { CallError } from "../src/session/port.ts";
import { type Intent, type Page, type PageRequest, PROJECT_REPLY_MS, type Submitted } from "../src/session/protocol.ts";
import { deferred, enterFret, operation, requestFor, startManagedRust, state } from "./guitar-test.ts";
import { type RustPort, startRust } from "./rust.ts";

const placed = () => true;
const threeFour = { kind: "meter", beats: 3, unit: 4 } as const;
const sixEight = { kind: "meter", beats: 6, unit: 8 } as const;
let rust: RustPort;

beforeEach(() => {
  rust = startRust();
});
afterEach(() => {
  vi.useRealTimers();
  rust.end();
});

function draft(editor: Editor, kind: BarContextKind = "meter") {
  const basis = editor.beginBarContext(state(editor), kind, placed);
  if (!basis) throw new Error(`The ${kind} draft did not open.`);
  return basis;
}

async function tail(editor: Editor) {
  await editor.open("guitar");
  await enterFret(editor, 3);
  for (let beat = 0; beat < 3; beat += 1) await editor.perform({ do: "time", by: 1 });
  expect(currentStop(state(editor))).toMatchObject({ number: 1, onset: "3", event: null });
}

test.each(["no command", "empty Redo", "empty Clear", "Copy"] as const)(
  "a real meter refusal after %s keeps the written note and permits a legal correction",
  async (previous) => {
    const submit = vi.fn(rust.submit);
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitar");
    for (let beat = 0; beat < 3; beat += 1) await editor.perform({ do: "time", by: 1 });
    await enterFret(editor, 0);
    if (previous === "empty Redo") await editor.perform({ do: "redo" });
    if (previous === "empty Clear") {
      await editor.perform({ do: "goto", bar: 2 });
      await editor.bars("clear");
      await editor.perform({ do: "goto", bar: 1 });
      await editor.perform({ do: "edge", to: "last" });
    }
    if (previous === "Copy") await editor.bars("copy");
    const before = state(editor);
    const point = currentStop(before);
    const note = selectedNote(before);
    expect(point.onset).toBe("3");
    expect(note?.stop).toMatchObject({ fret: 0 });
    if (previous === "Copy") expect(before.page.clipboard).toMatchObject({ count: 1 });
    else expect(before.page.clipboard).toBe(previous === "no command" ? undefined : null);

    const basis = draft(editor);
    submit.mockClear();
    const refusal = await editor.applyBarContext(basis, { kind: "meter", beats: 2, unit: 4 }, placed);
    const sent = submit.mock.results[0];
    if (sent?.type !== "return") throw new Error("Missing Host response.");
    const { reply, page: refused } = await sent.value;
    if (reply.result !== "refused") throw new Error("The Host did not refuse the shorter bar.");
    expect(refusal).toEqual({ kind: "refused", message: reply.refusal.message });
    expect(submit).toHaveBeenCalledTimes(1);
    expect(state(editor).page).toBe(before.page);
    expect(selectedNote(state(editor))).toEqual(note);
    expect(refused).toMatchObject({
      score: before.page.score,
      lastOperation: before.page.lastOperation,
      staff: before.page.staff,
      voice: before.page.voice,
      canUndo: true,
      canRedo: false,
    });
    expect(refused.clipboard).toEqual(before.page.clipboard ?? undefined);

    expect(await editor.applyBarContext(basis, { kind: "meter", beats: 9, unit: 8 }, placed)).toEqual({
      kind: "applied",
    });
    expect(editor.finishBarContext(basis)).toBe(true);
    expect(state(editor).page.score.revision).toBe(String(BigInt(before.page.score.revision) + 1n));
    expect(state(editor).page.score.measures[0]?.meter).toEqual({ beats: 9, unit: 8 });
    expect(state(editor).page.clipboard).toEqual(before.page.clipboard ?? undefined);
    await editor.perform({ do: "undo" });
    expect(state(editor).page.score.measures[0]?.meter).toEqual({ beats: 4, unit: 4 });
    expect(selectedNote(state(editor))).toEqual(note);
    const live = await rust.read(before.page.score.session, requestFor(state(editor).page));
    expect(live.clipboard).toEqual(before.page.clipboard ?? undefined);
  },
);

test("a real clarinet key refusal after empty Redo releases only that draft", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("clarinet");
  await editor.perform({ do: "redo" });
  const before = state(editor);
  expect(before.page.clipboard).toBeNull();
  const basis = draft(editor, "key");
  submit.mockClear();
  expect(await editor.applyBarContext(basis, { kind: "key", fifths: -7 }, placed)).toEqual({
    kind: "refused",
    message: "This instrument cannot represent the concert key for that written signature.",
  });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(state(editor).page).toBe(before.page);
  expect(editor.finishBarContext(basis)).toBe(true);
});

test("a test-only invalid clef sent to the Host produces a definite refusal after empty Redo", async () => {
  const submit = vi.fn(async (intent: Intent, request: PageRequest) => {
    const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
    // The chooser only offers pitched clefs. Substitute an invalid clef at the transport boundary.
    if (edit?.do !== "setClef") return rust.submit(intent, request);
    return rust.submit({ ...intent, action: { do: "edit", edits: [{ ...edit, clef: "percussion" }] } }, request);
  });
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  await editor.perform({ do: "redo" });
  const before = state(editor);
  expect(before.page.clipboard).toBeNull();
  const basis = draft(editor, "clef");
  submit.mockClear();
  expect(await editor.applyBarContext(basis, { kind: "clef", clef: "alto" }, placed)).toEqual({
    kind: "refused",
    message: "Choose one of the six pitched clefs.",
  });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(state(editor).page).toBe(before.page);
  expect(editor.finishBarContext(basis)).toBe(true);
});

test.each(["null then omitted", "omitted then null", "present vs absent", "changed token", "changed count"] as const)(
  "two corroborating reads after an inadmissible meter acknowledgement: %s",
  async (representation) => {
    let replaceClipboard = false;
    let replacedReads = 0;
    const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
      const accepted = await rust.submit(...args);
      // The exact receipt is usable, but its page cannot corroborate the projection.
      return replaceClipboard ? { ...accepted, page: { ...accepted.page, clipboard: null } } : accepted;
    });
    const read = vi.fn(async (...args: Parameters<RustPort["read"]>) => {
      const page = await rust.read(...args);
      if (!replaceClipboard) return page;
      const { clipboard, ...empty } = page;
      if (!clipboard) throw new Error("Missing the copied bar.");
      const first = ++replacedReads === 1;
      switch (representation) {
        case "null then omitted":
          return first ? { ...empty, clipboard: null } : empty;
        case "omitted then null":
          return first ? empty : { ...empty, clipboard: null };
        case "present vs absent":
          return first ? empty : page;
        case "changed token":
          return first ? { ...page, clipboard: { ...clipboard, token: operation() } } : page;
        case "changed count":
          return first ? { ...page, clipboard: { ...clipboard, count: 2 } } : page;
      }
    });
    const editor = new Editor({ ...rust, submit, read });
    await tail(editor);
    await editor.bars("copy");
    const before = state(editor);
    expect(before.page.clipboard).toMatchObject({ count: 1 });
    const basis = draft(editor);
    submit.mockClear();
    read.mockClear();
    replaceClipboard = true;

    const result = await editor.applyBarContext(basis, threeFour, placed);
    expect(read).toHaveBeenCalledTimes(2);
    expect(read.mock.calls[0]).toEqual(read.mock.calls[1]);
    if (representation === "null then omitted" || representation === "omitted then null") {
      expect(result).toEqual({ kind: "applied" });
      expect(state(editor).page.clipboard).toBe(representation === "null then omitted" ? null : undefined);
    } else {
      expect(result).toMatchObject({ kind: "uncertain" });
      expect(state(editor).page).toBe(before.page);
      expect(editor.finishBarContext(basis)).toBe(false);
      replaceClipboard = false;
      expect(await editor.checkBarContext(basis)).toEqual({ kind: "applied" });
      expect(state(editor).page.clipboard).toEqual(before.page.clipboard);
    }
    const first = submit.mock.calls[0];
    for (const [intent, request] of submit.mock.calls) {
      expect(intent).toBe(first?.[0]);
      expect(request).toBe(first?.[1]);
    }
    expect(editor.finishBarContext(basis)).toBe(true);
    expect(state(editor).page.score.revision).toBe(String(BigInt(before.page.score.revision) + 1n));
    expect(state(editor).page.score.measures[0]?.meter).toEqual({ beats: 3, unit: 4 });
    expect(currentStop(state(editor)).onset).toBe("2");
    await editor.perform({ do: "undo" });
    expect(state(editor).page.score.measures[0]?.meter).toEqual({ beats: 4, unit: 4 });
  },
);

test("shortening a bar resolves the expired caret and changes only the target meter and generated empty time", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await tail(editor);
  const before = state(editor);
  const point = currentStop(before);
  const basis = draft(editor);
  expect(basis.measure.meter).toEqual({ beats: 4, unit: 4 });
  expect(basis.bar.meterEdit).toBe("full");
  submit.mockClear();

  expect(await editor.applyBarContext(basis, threeFour, placed)).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(1);
  const sent = submit.mock.calls[0];
  if (!sent) throw new Error("Missing bar edit.");
  expect(sent[0].action).toEqual({
    do: "edit",
    edits: [
      {
        do: "setMeter",
        staff: before.page.staff,
        at: { measure: point.measure, number: 1 },
        meter: { beats: 3, unit: 4 },
      },
    ],
  });
  expect(sent[1]).toMatchObject({
    staff: before.page.staff,
    voice: before.page.voice,
    caret: { measure: point.measure, onset: "3" },
  });
  expect(currentStop(state(editor))).toMatchObject({ measure: point.measure, number: 1, onset: "2", event: null });
  expect(
    state(editor)
      .page.score.measures.slice(0, 2)
      .map(({ meter }) => meter),
  ).toEqual([
    { beats: 3, unit: 4 },
    { beats: 4, unit: 4 },
  ]);
  expect(editor.finishBarContext(basis)).toBe(true);

  await editor.perform({ do: "undo" });
  const historical = await rust.submit(...sent);
  expect(historical.reply).toMatchObject({ result: "done", operation: sent[0].operation });
  expect(historical.page.score.revision).toBe(state(editor).page.score.revision);
  expect(historical.page.score.measures[0]?.meter).toEqual({ beats: 4, unit: 4 });
});

test("cancel, equal effective values, stale ink and concurrent Apply send at most one edit", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  const original = state(editor);
  expect(editor.beginBarContext(original, "meter", () => false)).toBeNull();
  const cancel = draft(editor, "key");
  expect(await editor.applyBarContext(cancel, { kind: "key", fifths: 1 }, placed)).toMatchObject({ kind: "refused" });
  expect(editor.finishBarContext(cancel)).toBe(true);
  const stale = draft(editor);
  let live = true;
  const applying = editor.applyBarContext(stale, threeFour, () => live);
  live = false;
  expect(await applying).toMatchObject({ kind: "conflict" });
  expect(state(editor).page).toBe(original.page);
  expect(submit).not.toHaveBeenCalled();
  expect(editor.finishBarContext(stale)).toBe(true);

  const basis = draft(editor);
  const pending = editor.applyBarContext(basis, threeFour, placed);
  expect(await editor.applyBarContext(basis, sixEight, placed)).toMatchObject({ kind: "refused" });
  expect(await pending).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(editor.finishBarContext(basis)).toBe(true);
});

test("a draft can't cross activation or retire after dispatch while its receipt is pending", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-bar-context-"));
  const documents = startManagedRust(library);
  try {
    const submit = vi.fn(documents.submit);
    let activation: number | undefined = 1;
    const editor = new Editor({ ...documents, submit }, undefined, {
      activationOf: () => activation,
      opened: () => {},
      existing: async () => {},
    });
    await editor.open("guitar");
    const original = state(editor);
    const basis = draft(editor);
    activation = undefined;
    expect(await editor.applyBarContext(basis, threeFour, placed)).toMatchObject({ kind: "conflict" });
    expect(submit).not.toHaveBeenCalled();
    expect(state(editor).page).toBe(original.page);
    expect(editor.finishBarContext(basis)).toBe(true);
    expect(editor.barContextAvailable()).toBe(false);

    activation = 2;
    const current = draft(editor);
    const waiting = deferred<Submitted>();
    const started = deferred<void>();
    submit.mockImplementationOnce(() => {
      started.resolve();
      return waiting.promise;
    });
    const applying = editor.applyBarContext(current, threeFour, placed);
    await started.promise;
    expect(editor.finishBarContext(current)).toBe(false);
    expect(editor.documentBlock("switch")).not.toBeNull();
    expect(editor.documentBlock("close")).not.toBeNull();
    const sent = submit.mock.calls[0];
    if (!sent) throw new Error("Missing pending operation.");
    waiting.resolve(await documents.submit(...sent));
    expect(await applying).toEqual({ kind: "applied" });
    expect(editor.finishBarContext(current)).toBe(true);
  } finally {
    documents.end();
    await documents.exited;
    await rm(library, { recursive: true });
  }
});

test("key and clef changes keep the selected tone and an explicit equal successor still ends propagation", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  await editor.perform({ do: "goto", bar: 2 });
  const setKey = async (fifths: number | "inherit") => {
    const basis = draft(editor, "key");
    expect(await editor.applyBarContext(basis, { kind: "key", fifths }, placed)).toEqual({ kind: "applied" });
    expect(editor.finishBarContext(basis)).toBe(true);
  };
  await setKey(-2);
  await editor.perform({ do: "goto", bar: 1 });
  await editor.perform({ do: "view", view: "staff" });
  const before = state(editor);
  const note = selectedNote(before);
  expect(note).not.toBeNull();
  await setKey(-2);
  await setKey(3);
  expect(currentBar(state(editor)).writtenKey).toBe(3);
  expect(state(editor).page.score.parts[0]?.staves[0]?.bars[1]).toMatchObject({
    writtenKey: -2,
    explicitKey: true,
    inheritedKey: 3,
  });
  expect(state(editor).page.score.parts[1]?.staves[0]?.bars[1]).toEqual(before.page.score.parts[1]?.staves[0]?.bars[1]);

  const clef = draft(editor, "clef");
  expect(await editor.applyBarContext(clef, { kind: "clef", clef: "bassOctaveDown" }, placed)).toEqual({
    kind: "applied",
  });
  expect(editor.finishBarContext(clef)).toBe(true);
  expect(currentBar(state(editor)).clef).toBe("bassOctaveDown");
  expect(state(editor).selected).toBe(before.selected);
  expect(selectedNote(state(editor))).toEqual(note);

  await editor.perform({ do: "goto", bar: 2 });
  await setKey("inherit");
  expect(currentBar(state(editor)).writtenKey).toBe(3);
  expect(currentBar(state(editor)).explicitKey).toBeUndefined();
  await editor.perform({ do: "undo" });
  expect(currentBar(state(editor))).toMatchObject({ writtenKey: -2, explicitKey: true, inheritedKey: 3 });
});

function alter(page: Page, target: object | undefined, change: object): Page {
  if (!target) throw new Error("Missing projected value.");
  Object.assign(target, change);
  return page;
}

test.each([
  [
    "a different equal-length meter",
    (page: Page) => alter(page, page.score.measures[0], { meter: { beats: 6, unit: 8 } }),
  ],
  ["an unrelated measure", (page: Page) => alter(page, page.score.measures[1], { section: "Changed" })],
  ["a wrong staff", (page: Page) => ({ ...page, staff: "otherStaff" })],
  ["a wrong voice", (page: Page) => ({ ...page, voice: 2 })],
  ["a wrong last legal stop", (page: Page) => ({ ...page, caret: page.caret - 1 })],
  ["a malformed stop", (page: Page) => alter(page, page.stops[page.caret], { beat: "4" })],
  [
    "a rewritten note",
    (page: Page) => {
      const first = page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
      return alter(page, first?.kind === "notes" ? first.notes[0] : undefined, { midi: 91 });
    },
  ],
  [
    "a broken nested projection",
    (page: Page) => alter(page, page.score.parts[0]?.staves[0]?.bars[0], { voices: [null] }),
  ],
] as const)("a reply and read with %s keep the original intent recoverable", async (_issue, change) => {
  let contradict = false;
  const submit = vi.fn(async (intent: Intent, request: PageRequest) => {
    const answer = await rust.submit(intent, request);
    return contradict ? { ...answer, page: change(answer.page) } : answer;
  });
  const read = async (...args: Parameters<RustPort["read"]>) => {
    const page = await rust.read(...args);
    return contradict ? change(page) : page;
  };
  const editor = new Editor({ ...rust, submit, read });
  await tail(editor);
  const original = state(editor);
  const basis = draft(editor);
  submit.mockClear();
  contradict = true;
  expect(await editor.applyBarContext(basis, threeFour, placed)).toMatchObject({ kind: "uncertain" });
  expect(state(editor).page).toBe(original.page);
  expect(editor.finishBarContext(basis)).toBe(false);
  expect(await editor.applyBarContext(basis, sixEight, placed)).toMatchObject({ kind: "uncertain" });
  contradict = false;
  expect(await editor.checkBarContext(basis)).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(3);
  const sent = submit.mock.calls[0];
  for (const [intent, request] of submit.mock.calls) {
    expect(intent).toBe(sent?.[0]);
    expect(request).toBe(sent?.[1]);
  }
  expect(editor.finishBarContext(basis)).toBe(true);
});

test("a verified authoritative read can recover a lost acknowledgement", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await tail(editor);
  const basis = draft(editor);
  submit.mockImplementationOnce(async (...args) => {
    await rust.submit(...args);
    throw new Error("The edit acknowledgement was lost.");
  });
  expect(await editor.applyBarContext(basis, threeFour, placed)).toEqual({ kind: "applied" });
  expect(currentStop(state(editor)).onset).toBe("2");
  expect(editor.finishBarContext(basis)).toBe(true);
});

test("a Host read recovers a shorter bar after empty Redo and both acknowledgements are lost", async () => {
  const submit = vi.fn(rust.submit);
  const read = vi.fn(rust.read);
  const editor = new Editor({ ...rust, submit, read });
  await tail(editor);
  await editor.perform({ do: "redo" });
  const before = state(editor);
  expect(before.page.clipboard).toBeNull();
  const revision = String(BigInt(before.page.score.revision) + 1n);
  const basis = draft(editor);
  submit.mockClear();
  read.mockClear();
  submit.mockImplementation(async (intent, request) => {
    await rust.submit(intent, request);
    throw new Error("The edit acknowledgement was lost.");
  });

  expect(await editor.applyBarContext(basis, threeFour, placed)).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(2);
  const first = submit.mock.calls[0];
  const retry = submit.mock.calls[1];
  if (!first || !retry) throw new Error("Missing meter edit deliveries.");
  expect(retry[0]).toBe(first[0]);
  expect(retry[1]).toBe(first[1]);
  expect(read).toHaveBeenCalledExactlyOnceWith(first[0].session, first[1]);
  const proof = read.mock.results[0];
  if (proof?.type !== "return") throw new Error("Missing Host read.");
  const page = await proof.value;
  expect(page).not.toHaveProperty("clipboard");
  expect(page.lastOperation).toBe(first[0].operation);
  expect(state(editor).page.score.revision).toBe(revision);
  expect(state(editor).page.score.measures[0]?.meter).toEqual({ beats: 3, unit: 4 });
  expect(currentStop(state(editor))).toMatchObject({ number: 1, onset: "2" });
  expect(editor.finishBarContext(basis)).toBe(true);

  submit.mockReset();
  read.mockReset();
  await editor.perform({ do: "undo" });
  const restored = state(editor).page;
  expect(restored.score.revision).toBe(String(BigInt(revision) + 1n));
  expect(restored.score.measures).toEqual(before.page.score.measures);
  expect(restored.score.parts).toEqual(before.page.score.parts);
  expect(restored).toMatchObject({ canUndo: true, canRedo: true });
});

test("Check consumes a verified late reply and keeps the original meter and placement after timeout", async () => {
  const submit = vi.fn(rust.submit);
  const read = vi.fn(rust.read);
  const editor = new Editor({ ...rust, submit, read });
  await tail(editor);
  const before = state(editor);
  const basis = draft(editor);
  submit.mockClear();
  read.mockResolvedValue(before.page);
  const late = deferred<Submitted>();
  submit
    .mockReturnValueOnce(late.promise)
    .mockRejectedValue(new CallError("badCall", "The retry delivery was rejected."));
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const choice = { ...threeFour, beats: 3 };
  const applying = editor.applyBarContext(basis, choice, placed);
  choice.beats = 4;
  await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS + 1);
  expect(await applying).toMatchObject({ kind: "uncertain" });
  expect(await editor.checkBarContext(basis)).toMatchObject({ kind: "uncertain" });
  expect(editor.finishBarContext(basis)).toBe(false);
  const sent = submit.mock.calls[0];
  if (!sent) throw new Error("Missing original edit.");
  expect(sent[0].action).toMatchObject({ edits: [{ meter: { beats: 3, unit: 4 } }] });
  for (const [intent, request] of submit.mock.calls) {
    expect(intent).toBe(sent[0]);
    expect(request).toBe(sent[1]);
  }
  late.resolve(await rust.submit(...sent));
  await vi.advanceTimersByTimeAsync(0);
  expect(state(editor).page).toBe(before.page);
  expect(await editor.checkBarContext(basis)).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(3);
  expect(editor.finishBarContext(basis)).toBe(true);
});

test("a definite late refusal releases the draft without changing selection or Undo", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  for (let beat = 0; beat < 3; beat += 1) await editor.perform({ do: "time", by: 1 });
  await enterFret(editor, 3);
  const before = state(editor);
  const basis = draft(editor);
  submit.mockClear();
  const late = deferred<Submitted>();
  submit
    .mockReturnValueOnce(late.promise)
    .mockRejectedValueOnce(new CallError("badCall", "The second call was rejected."));

  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const applying = editor.applyBarContext(basis, threeFour, placed);
  await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS + 1);
  expect(await applying).toMatchObject({ kind: "uncertain" });
  const sent = submit.mock.calls[0];
  if (!sent) throw new Error("Missing the pending edit.");
  late.resolve(await rust.submit(...sent));
  await vi.advanceTimersByTimeAsync(0);
  expect(await editor.checkBarContext(basis)).toMatchObject({ kind: "refused" });
  expect(state(editor).page).toBe(before.page);
  expect(state(editor).selected).toBe(before.selected);
  expect(editor.finishBarContext(basis)).toBe(true);
});

test("a competing revision supersedes a stale draft without applying the requested meter", async () => {
  const editor = new Editor({
    ...rust,
    submit: async (intent, request) => {
      const { measure, number } = currentStop(state(editor));
      await rust.submit(
        {
          ...intent,
          operation: operation(),
          action: { do: "edit", edits: [{ do: "setSection", at: { measure, number }, label: "Verse" }] },
        },
        request,
      );
      return rust.submit(intent, request);
    },
  });
  await editor.open("guitar");
  const basis = draft(editor);
  expect(await editor.applyBarContext(basis, threeFour, placed)).toMatchObject({ kind: "conflict" });
  expect(state(editor).page.score.measures[0]).toMatchObject({ section: "Verse", meter: { beats: 4, unit: 4 } });
  expect(editor.finishBarContext(basis)).toBe(true);
});

test("a same-duration meter keeps an existing cross-bar tie and a different duration is refused", async () => {
  const editor = new Editor(rust);
  await tail(editor);
  const opening = draft(editor);
  expect(await editor.applyBarContext(opening, threeFour, placed)).toEqual({ kind: "applied" });
  expect(editor.finishBarContext(opening)).toBe(true);
  await enterFret(editor, 5);
  await editor.perform({ do: "goto", bar: 2 });
  await enterFret(editor, 5);
  await editor.perform({ do: "time", by: -1 });
  const selected = state(editor);
  const link = tieGesture(selected);
  if (link?.endpoint !== "from") throw new Error("Missing tie across the bar line.");
  await editor.perform(link, selected.page.score, placed);
  const tied = selectedNote(state(editor));
  expect(tied?.tieTo).toBeDefined();

  const basis = draft(editor);
  expect(await editor.applyBarContext(basis, sixEight, placed)).toEqual({ kind: "applied" });
  expect(selectedNote(state(editor))).toEqual(tied);
  expect(editor.finishBarContext(basis)).toBe(true);
  const growth = draft(editor);
  expect(await editor.applyBarContext(growth, { kind: "meter", beats: 4, unit: 4 }, placed)).toMatchObject({
    kind: "refused",
  });
  expect(editor.finishBarContext(growth)).toBe(true);
  expect(selectedNote(state(editor))).toEqual(tied);
});

test.each(["piano", "clarinet", "electricGuitar7"] as const)(
  "a %s uses the same verified path for all three properties",
  async (instrument) => {
    const editor = new Editor(rust);
    await editor.open(instrument);
    const meter = draft(editor);
    expect(await editor.applyBarContext(meter, { kind: "meter", beats: 12, unit: 8 }, placed)).toEqual({
      kind: "applied",
    });
    expect(editor.finishBarContext(meter)).toBe(true);
    const key = draft(editor, "key");
    expect(await editor.applyBarContext(key, { kind: "key", fifths: -2 }, placed)).toEqual({ kind: "applied" });
    expect(editor.finishBarContext(key)).toBe(true);
    const clef = draft(editor, "clef");
    expect(await editor.applyBarContext(clef, { kind: "clef", clef: "tenor" }, placed)).toEqual({ kind: "applied" });
    expect(editor.finishBarContext(clef)).toBe(true);
    expect(currentBar(state(editor))).toMatchObject({ writtenKey: -2, clef: "tenor" });
  },
);

test("percussion and a selected bar range do not offer a context editor", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("percussion");
  expect(editor.barContextAvailable()).toBe(false);
  expect(editor.beginBarContext(state(editor), "clef", placed)).toBeNull();
  await editor.open("guitar");
  await editor.perform({ do: "extendBars", by: 1 });
  expect(state(editor).range?.kind).toBe("bars");
  expect(editor.barContextAvailable()).toBe(false);
  expect(editor.beginBarContext(state(editor), "meter", placed)).toBeNull();
  expect(submit).not.toHaveBeenCalled();
});

test("equal-length capability only offers a different signature when the meter choices contain one", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  const bar = { ...currentBar(state(editor)), meterEdit: "equalLength" as const };
  const measure = draft(editor).measure;
  for (const [beats, unit] of [
    [4, 4],
    [2, 4],
    [9, 8],
    [12, 8],
  ] as const) {
    expect(barContextEligible(bar, { ...measure, meter: { beats, unit } }, "meter")).toBe(false);
  }
  for (const meter of [
    { beats: 3, unit: 4 },
    { beats: 6, unit: 8 },
  ]) {
    const target = { ...measure, meter };
    expect(barContextEligible(bar, target, "meter")).toBe(true);
    expect(barContextMeterChoices(bar, target)).toEqual([
      { beats: 3, unit: 4 },
      { beats: 6, unit: 8 },
    ]);
  }
  const unsupported = { ...measure, meter: { beats: 2, unit: 2 } };
  expect(barContextEligible(bar, unsupported, "meter")).toBe(true);
  expect(barContextMeterChoices(bar, unsupported)).toEqual([{ beats: 4, unit: 4 }]);
});

test("clef changes, Undo and Redo keep empty staff entry reachable on a standard guitar", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  for (let string = 1; string < 6; string += 1) await editor.perform({ do: "line", by: -1 });
  await editor.perform({ do: "view", view: "staff" });
  expect(pitchAtCaret(state(editor))).toEqual({ step: "B", alteration: 0, octave: 4 });
  const basis = draft(editor, "clef");
  expect(await editor.applyBarContext(basis, { kind: "clef", clef: "bass" }, placed)).toEqual({ kind: "applied" });
  expect(editor.finishBarContext(basis)).toBe(true);
  expect(pitchAtCaret(state(editor))).toEqual({ step: "E", alteration: 0, octave: 3 });
  await editor.perform({ do: "undo" });
  expect(currentBar(state(editor)).clef).toBe("trebleOctaveDown");
  expect(pitchAtCaret(state(editor))).toBeDefined();
  await editor.perform({ do: "redo" });
  expect(currentBar(state(editor)).clef).toBe("bass");
  expect(pitchAtCaret(state(editor))).toEqual({ step: "E", alteration: 0, octave: 3 });
  await editor.perform({ do: "confirm" });
  expect(selectedNote(state(editor))).toMatchObject({ midi: 40, stop: { string: 6, fret: 0 } });
});

test("a truncated key ladder is insufficient even when both the receipt and recovery read carry it", async () => {
  let contradict = false;
  const truncate = (page: Page) => {
    const bar = page.score.parts[0]?.staves[0]?.bars[0];
    return alter(page, bar, { ladder: bar?.ladder.slice(0, 1) });
  };
  const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
    const answer = await rust.submit(...args);
    return contradict ? { ...answer, page: truncate(answer.page) } : answer;
  });
  const read = async (...args: Parameters<RustPort["read"]>) => {
    const page = await rust.read(...args);
    return contradict ? truncate(page) : page;
  };
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitar");
  const before = state(editor);
  const basis = draft(editor, "key");
  contradict = true;
  expect(await editor.applyBarContext(basis, { kind: "key", fifths: -2 }, placed)).toMatchObject({ kind: "uncertain" });
  expect(state(editor).page).toBe(before.page);
  contradict = false;
  expect(await editor.checkBarContext(basis)).toEqual({ kind: "applied" });
  expect(currentBar(state(editor)).ladder.length).toBeGreaterThan(20);
  expect(editor.finishBarContext(basis)).toBe(true);
});

test("a fretted entry endpoint that disagrees with a checked read keeps the acknowledged edit pending", async () => {
  let contradict = false;
  const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
    const answer = await rust.submit(...args);
    const pitch = answer.page.score.parts[0]?.staves[0]?.bars[0]?.ladder[0]?.pitch;
    if (contradict) alter(answer.page, pitch, { alteration: 0 });
    return answer;
  });
  const editor = new Editor({ ...rust, submit });
  await editor.open("electricGuitar7");
  const before = state(editor);
  const basis = draft(editor, "key");
  contradict = true;
  expect(await editor.applyBarContext(basis, { kind: "key", fifths: -2 }, placed)).toMatchObject({ kind: "uncertain" });
  expect(state(editor).page).toBe(before.page);
  contradict = false;
  expect(await editor.checkBarContext(basis)).toEqual({ kind: "applied" });
  expect(currentBar(state(editor)).ladder[0]?.pitch).toEqual({ step: "B", alteration: -1, octave: 2 });
  expect(editor.finishBarContext(basis)).toBe(true);
});

test.each(["scratch", "managed"] as const)(
  "a %s project only returns to clean after the authoritative read confirms the exact inverse edit",
  async (kind) => {
    const library = await mkdtemp(join(tmpdir(), "too-loud-bar-context-dirty-"));
    const port = startManagedRust(library);
    let lie = false;
    const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
      const answer = await port.submit(...args);
      if (!lie) return answer;
      const { page } = answer;
      return {
        ...answer,
        page: page.project ? { ...page, project: { ...page.project, dirty: false } } : { ...page, scratchDirty: false },
      };
    });
    const read = vi.fn(port.read);
    try {
      const editor = new Editor({ ...port, submit, read }, undefined, {
        activationOf: () => 1,
        opened: () => {},
        existing: async () => {},
      });
      await editor.open("guitar");
      if (kind === "managed") expect(await editor.saveDocument()).toBe(true);
      const isDirty = () => {
        const { page } = state(editor);
        return kind === "managed" ? page.project?.dirty : page.scratchDirty;
      };
      expect(isDirty()).toBe(false);
      const set = async (choice: typeof threeFour | typeof sixEight | { kind: "meter"; beats: 4; unit: 4 }) => {
        const basis = draft(editor);
        expect(await editor.applyBarContext(basis, choice, placed)).toEqual({ kind: "applied" });
        expect(editor.finishBarContext(basis)).toBe(true);
      };

      lie = true;
      await set(threeFour);
      expect(isDirty()).toBe(true);
      read.mockClear();
      await set(sixEight);
      expect(read).toHaveBeenCalledTimes(1);
      expect(isDirty()).toBe(true);

      lie = false;
      read.mockClear();
      await set({ kind: "meter", beats: 4, unit: 4 });
      expect(read).toHaveBeenCalledTimes(1);
      expect(isDirty()).toBe(false);
    } finally {
      port.end();
      await port.exited;
      await rm(library, { recursive: true });
    }
  },
);

test.each(["key", "clef", "clean meter"] as const)(
  "a checked %s edit accepts a later live page without replaying or replacing either operation",
  async (kind) => {
    const library = await mkdtemp(join(tmpdir(), "too-loud-bar-context-history-"));
    const port = startManagedRust(library);
    const later = operation();
    let interleave = false;
    const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
      const [intent, request] = args;
      const accepted = await port.submit(...args);
      if (interleave) {
        interleave = false;
        if (accepted.reply.result !== "done") throw new Error("Missing accepted bar edit.");
        const stop = accepted.page.stops[accepted.page.caret];
        if (!stop) throw new Error("Missing accepted placement.");
        if (kind === "clean meter") expect(accepted.page.project?.dirty).toBe(false);
        const { measure, number } = stop;
        const newer = await port.submit(
          {
            ...intent,
            expected: accepted.reply.revision,
            operation: later,
            action: { do: "edit", edits: [{ do: "setSection", at: { measure, number }, label: "Verse" }] },
          },
          request,
        );
        expect(newer.reply).toMatchObject({ result: "done", operation: later });
      }
      return accepted;
    });
    try {
      const editor = new Editor({ ...port, submit }, undefined, {
        activationOf: () => 1,
        opened: () => {},
        existing: async () => {},
      });
      await editor.open("guitar");
      if (kind === "clean meter") {
        expect(await editor.saveDocument()).toBe(true);
        const basis = draft(editor);
        expect(await editor.applyBarContext(basis, threeFour, placed)).toEqual({ kind: "applied" });
        expect(editor.finishBarContext(basis)).toBe(true);
      }
      const basis = draft(editor, kind === "clean meter" ? "meter" : kind);
      const choice =
        kind === "key"
          ? ({ kind, fifths: 3 } as const)
          : kind === "clef"
            ? ({ kind, clef: "bass" } as const)
            : ({ kind: "meter", beats: 4, unit: 4 } as const);
      submit.mockClear();
      interleave = true;
      expect(await editor.applyBarContext(basis, choice, placed)).toMatchObject({ kind: "conflict" });
      expect(submit).toHaveBeenCalledTimes(1);
      expect(editor.finishBarContext(basis)).toBe(true);
      expect(state(editor).page.lastOperation).toBe(later);
      expect(state(editor).page.score.revision).toBe(String(BigInt(basis.revision) + 2n));
      expect(state(editor).page.score.measures[0]).toMatchObject({ section: "Verse", meter: { beats: 4, unit: 4 } });
      if (kind === "key") expect(currentBar(state(editor)).writtenKey).toBe(3);
      if (kind === "clef") expect(currentBar(state(editor)).clef).toBe("bass");
      if (kind === "clean meter") expect(state(editor).page.project?.dirty).toBe(true);
    } finally {
      port.end();
      await port.exited;
      await rm(library, { recursive: true });
    }
  },
);

test("Check keeps the original acceptance pending until a newer page proves the same live named lane", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-bar-context-bad-history-"));
  const port = startManagedRust(library);
  const later = operation();
  const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
    const [intent, request] = args;
    const accepted = await port.submit(...args);
    const { measure, number } = accepted.page.score.measures[0] ?? {};
    if (!measure || number !== 1 || accepted.reply.result !== "done") throw new Error("Missing key edit.");
    const newer = await port.submit(
      {
        ...intent,
        expected: accepted.reply.revision,
        operation: later,
        action: { do: "edit", edits: [{ do: "setSection", at: { measure, number }, label: "Verse" }] },
      },
      request,
    );
    expect(newer.reply.result).toBe("done");
    return accepted;
  });
  let manipulate: (page: Page) => Page = (page) => page;
  const read = vi.fn(async (...args: Parameters<RustPort["read"]>) => manipulate(await port.read(...args)));
  try {
    const editor = new Editor({ ...port, submit, read }, undefined, {
      activationOf: () => 1,
      opened: () => {},
      existing: async () => {},
    });
    await editor.open("guitarDuo");
    await editor.saveDocument();
    const before = state(editor);
    const basis = draft(editor, "key");
    const wrongStaff = before.page.score.parts[1]?.staves[0]?.staff;
    if (!wrongStaff || !before.page.project) throw new Error("Expected a second guitar and a saved project.");
    const { project } = before.page;
    manipulate = (page) => ({ ...page, staff: wrongStaff });
    expect(await editor.applyBarContext(basis, { kind: "key", fifths: 3 }, placed)).toMatchObject({
      kind: "uncertain",
    });
    for (const bad of [
      () => before.page,
      (page: Page) => ({ ...page, project: { ...project, id: "999" } }),
      (page: Page) => ({ ...page, lastOperation: null }),
      (page: Page) => alter(page, page.score.parts[0]?.staves[0]?.bars[0], { voices: [null] }),
    ]) {
      manipulate = bad;
      expect(await editor.checkBarContext(basis)).toMatchObject({ kind: "uncertain" });
      expect(editor.finishBarContext(basis)).toBe(false);
      expect(state(editor).page).toBe(before.page);
    }
    manipulate = (page) => page;
    expect(await editor.checkBarContext(basis)).toMatchObject({ kind: "conflict" });
    expect(submit).toHaveBeenCalledTimes(1);
    expect(read).toHaveBeenCalledTimes(6);
    expect(state(editor).page.lastOperation).toBe(later);
    expect(state(editor).page.score.measures[0]?.section).toBe("Verse");
    expect(editor.finishBarContext(basis)).toBe(true);
  } finally {
    port.end();
    await port.exited;
    await rm(library, { recursive: true });
  }
});

test.each(["Apply", "Check"] as const)(
  "%s keeps a confirmed key edit in history after Rust removes its original staff",
  async (finishWith) => {
    const library = await mkdtemp(join(tmpdir(), "too-loud-bar-context-missing-staff-"));
    const port = startManagedRust(library);
    const deletion = operation();
    let interleave = true;
    const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
      const [intent, request] = args;
      const accepted = await port.submit(...args);
      if (interleave) {
        interleave = false;
        const part = accepted.page.score.parts[0]?.part;
        if (!part || accepted.reply.result !== "done") throw new Error("Missing first guitar or accepted key edit.");
        const removed = await port.submit(
          {
            ...intent,
            expected: accepted.reply.revision,
            operation: deletion,
            action: { do: "deletePart", part, confirmed: true },
          },
          request,
        );
        expect(removed.reply).toMatchObject({ result: "done", operation: deletion });
        expect(removed.page.staff).not.toBe(request.staff);
      }
      return accepted;
    });
    let delayFallback = finishWith === "Check";
    const originalLaneErrors: string[] = [];
    const read = vi.fn(async (...args: Parameters<RustPort["read"]>) => {
      if (delayFallback && args[1].staff === null) throw new Error("The replacement page did not arrive.");
      try {
        return await port.read(...args);
      } catch (error) {
        if (error instanceof CallError) originalLaneErrors.push(error.reason);
        throw error;
      }
    });
    try {
      const editor = new Editor({ ...port, submit, read }, undefined, {
        activationOf: () => 1,
        opened: () => {},
        existing: async () => {},
      });
      await editor.open("guitarDuo");
      expect(await editor.saveDocument()).toBe(true);
      const before = state(editor);
      const remaining = before.page.score.parts[1]?.staves[0]?.staff;
      expect(remaining).toBeDefined();
      const basis = draft(editor, "key");
      const result = await editor.applyBarContext(basis, { kind: "key", fifths: 3 }, placed);
      if (finishWith === "Check") {
        expect(result).toMatchObject({ kind: "uncertain" });
        expect(editor.finishBarContext(basis)).toBe(false);
        expect(state(editor).page).toBe(before.page);
        delayFallback = false;
        expect(await editor.checkBarContext(basis)).toMatchObject({ kind: "conflict" });
      } else {
        expect(result).toMatchObject({ kind: "conflict" });
      }
      expect(originalLaneErrors).toContain("unknownVoice");
      expect(submit).toHaveBeenCalledTimes(1);
      expect(read.mock.calls.length).toBeLessThanOrEqual(finishWith === "Apply" ? 3 : 6);
      expect(editor.finishBarContext(basis)).toBe(true);
      expect(state(editor).page).toMatchObject({
        score: { revision: String(BigInt(basis.revision) + 2n) },
        lastOperation: deletion,
        staff: remaining,
        voice: 1,
        project: { id: before.page.project?.id, dirty: true },
      });
      expect(state(editor).page.score.parts).toHaveLength(1);
      await editor.perform({ do: "undo" });
      expect(state(editor).page.score.parts).toHaveLength(2);
      expect(state(editor).page.score.parts[0]?.staves[0]?.bars[0]?.writtenKey).toBe(3);
      expect(state(editor).page.project?.dirty).toBe(true);
      await editor.perform({ do: "undo" });
      expect(state(editor).page.score.parts[0]?.staves[0]?.bars[0]?.writtenKey).toBe(1);
      expect(state(editor).page.project?.dirty).toBe(false);
    } finally {
      port.end();
      await port.exited;
      await rm(library, { recursive: true });
    }
  },
);

test("a repaired placement cannot replace an original lane still listed in live topology", async () => {
  const later = operation();
  const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
    const [intent, request] = args;
    const accepted = await rust.submit(...args);
    const at = accepted.page.score.measures[0];
    if (!at || accepted.reply.result !== "done") throw new Error("Missing accepted key edit.");
    const newer = await rust.submit(
      {
        ...intent,
        expected: accepted.reply.revision,
        operation: later,
        action: {
          do: "edit",
          edits: [{ do: "setSection", at: { measure: at.measure, number: at.number }, label: "Verse" }],
        },
      },
      request,
    );
    expect(newer.reply.result).toBe("done");
    return accepted;
  });
  let missing: string | null = null;
  const read = vi.fn((...args: Parameters<RustPort["read"]>) =>
    missing !== null && args[1].staff === missing
      ? Promise.reject(new CallError("unknownVoice", "The requested voice is unavailable."))
      : rust.read(...args),
  );
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitarDuo");
  const second = state(editor).page.score.parts[1]?.staves[0]?.staff;
  if (!second) throw new Error("Missing second guitar.");
  expect(await editor.selectTrack(second, state(editor).page.score)).toBe(true);
  const before = state(editor);
  const basis = draft(editor, "key");
  read.mockClear();
  missing = second;
  expect(await editor.applyBarContext(basis, { kind: "key", fifths: 3 }, placed)).toMatchObject({ kind: "uncertain" });
  expect(read.mock.calls.some(([, request]) => request.staff === null)).toBe(true);
  expect(state(editor).page).toBe(before.page);
  expect(editor.finishBarContext(basis)).toBe(false);
  missing = null;
  expect(await editor.checkBarContext(basis)).toMatchObject({ kind: "conflict" });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(editor.finishBarContext(basis)).toBe(true);
  expect(state(editor).page.staff).toBe(second);
  expect(state(editor).page.lastOperation).toBe(later);
  expect(state(editor).page.score.measures[0]?.section).toBe("Verse");
});

test("a confirmed key receipt settles on voice 1 after the original voice 2 is undone", async () => {
  const undidKey = operation();
  const undidVoice = operation();
  const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
    const [intent, request] = args;
    const accepted = await rust.submit(...args);
    if (intent.action.do !== "edit" || intent.action.edits[0]?.do !== "setWrittenKey") return accepted;
    if (accepted.reply.result !== "done") throw new Error("Missing accepted key edit.");
    const undo = (expected: string, operation: string) =>
      rust.submit({ ...intent, expected, operation, action: { do: "undo" } }, request);
    const key = await undo(accepted.reply.revision, undidKey);
    if (key.reply.result !== "done") throw new Error("The key was not undone.");
    const voice = await undo(key.reply.revision, undidVoice);
    expect(voice.reply).toMatchObject({ result: "done", operation: undidVoice });
    expect(voice.page.voice).toBe(1);
    return accepted;
  });
  const denied: string[] = [];
  const read = vi.fn(async (...args: Parameters<RustPort["read"]>) => {
    try {
      return await rust.read(...args);
    } catch (error) {
      if (error instanceof CallError) denied.push(error.reason);
      throw error;
    }
  });
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitar");
  const original = state(editor);
  const added = editor.beginStructure(original, { do: "addVoice", staff: original.page.staff, voice: 2 });
  if (!added) throw new Error("The voice draft did not open.");
  expect(await editor.applyStructure(added, placed)).toEqual({ kind: "applied" });
  expect(editor.finishStructure(added)).toBe(true);
  expect(state(editor).page.voice).toBe(2);

  const basis = draft(editor, "key");
  submit.mockClear();
  read.mockClear();
  expect(await editor.applyBarContext(basis, { kind: "key", fifths: 3 }, placed)).toMatchObject({ kind: "conflict" });
  expect(denied).toContain("unknownVoice");
  expect(submit).toHaveBeenCalledTimes(1);
  expect(read.mock.calls.length).toBeLessThanOrEqual(3);
  expect(state(editor).page).toMatchObject({
    staff: original.page.staff,
    voice: 1,
    lastOperation: undidVoice,
    canUndo: false,
    canRedo: true,
  });
  expect(currentBar(state(editor)).voices.map(({ voice }) => voice)).toEqual([1]);
  expect(currentBar(state(editor)).writtenKey).toBe(1);
  expect(editor.finishBarContext(basis)).toBe(true);
  await editor.perform({ do: "redo" });
  expect(currentBar(state(editor)).voices.map(({ voice }) => voice)).toEqual([1, 2]);
  expect(state(editor).page.canRedo).toBe(true);
});

test.each(["exact replay", "malformed replay followed by Check"] as const)(
  "a permanently lost acknowledgement after a deleted staff recovers by %s",
  async (recovery) => {
    const deletion = operation();
    let loseFirst = true;
    let malform = recovery !== "exact replay";
    let originalReceipt: Submitted["reply"] | undefined;
    const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
      const [intent, request] = args;
      const result = await rust.submit(...args);
      if (result.reply.result !== "done") throw new Error("Missing the edit receipt.");
      if (loseFirst) {
        loseFirst = false;
        originalReceipt = result.reply;
        const part = result.page.score.parts[0]?.part;
        if (!part) throw new Error("Missing the edited part.");
        const removed = await rust.submit(
          {
            ...intent,
            expected: result.reply.revision,
            operation: deletion,
            action: { do: "deletePart", part, confirmed: true },
          },
          request,
        );
        expect(removed.reply).toMatchObject({ result: "done", operation: deletion });
        throw new Error("The original acknowledgement was permanently lost.");
      }
      expect(result.reply).toEqual(originalReceipt);
      expect(result.page.lastOperation).toBe(deletion);
      expect(result.page.staff).not.toBe(request.staff);
      return malform ? { ...result, reply: { ...result.reply, operation: operation() } } : result;
    });
    const read = vi.fn(rust.read);
    const editor = new Editor({ ...rust, submit, read });
    await editor.open("guitarDuo");
    const before = state(editor);
    const basis = draft(editor, "key");
    const result = await editor.applyBarContext(basis, { kind: "key", fifths: 3 }, placed);
    expect(submit).toHaveBeenCalledTimes(2);
    if (recovery === "exact replay") {
      expect(result).toMatchObject({ kind: "conflict" });
    } else {
      expect(result).toMatchObject({ kind: "uncertain" });
      expect(state(editor).page).toBe(before.page);
      expect(editor.finishBarContext(basis)).toBe(false);
      malform = false;
      expect(await editor.checkBarContext(basis)).toMatchObject({ kind: "conflict" });
      expect(submit).toHaveBeenCalledTimes(3);
    }
    const original = submit.mock.calls[0];
    for (const [intent, request] of submit.mock.calls) {
      expect(intent).toBe(original?.[0]);
      expect(request).toBe(original?.[1]);
    }
    expect(read.mock.calls.length).toBeLessThanOrEqual(recovery === "exact replay" ? 3 : 6);
    expect(state(editor).page.lastOperation).toBe(deletion);
    expect(state(editor).page.staff).toBe(before.page.score.parts[1]?.staves[0]?.staff);
    expect(editor.finishBarContext(basis)).toBe(true);
  },
);

test.each(["copy", "invalid clipboard", "save", "copy after a lost response", "save after a lost response"] as const)(
  "a corroborated key acknowledgement can settle after a same-revision %s",
  async (intervening) => {
    const library = await mkdtemp(join(tmpdir(), "too-loud-bar-context-same-revision-"));
    const port = startManagedRust(library);
    const copy = operation();
    let copied: Page["clipboard"];
    let brokenClipboard = intervening === "invalid clipboard";
    const saving = intervening.startsWith("save");
    const losing = intervening.endsWith("lost response");
    let didIntervene = false;
    const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
      const [intent, request] = args;
      const accepted = await port.submit(...args);
      if (didIntervene || intent.action.do !== "edit" || intent.action.edits[0]?.do !== "setWrittenKey")
        return accepted;
      didIntervene = true;
      const head = accepted.page.score.measures[0];
      if (!head || accepted.reply.result !== "done") throw new Error("Missing key receipt.");
      if (saving) {
        expect(accepted.page.project?.dirty).toBe(true);
        const saved = await port.project({
          action: "save",
          session: intent.session,
          revision: accepted.reply.revision,
          operation: operation(),
        });
        expect(saved).toMatchObject({ kind: "saved", project: { id: accepted.page.project?.id, dirty: false } });
      } else {
        const at = { measure: head.measure, number: head.number };
        const result = await port.submit(
          {
            ...intent,
            expected: accepted.reply.revision,
            operation: copy,
            action: { do: "bars", command: "copy", from: at, to: at },
          },
          request,
        );
        expect(result.reply).toMatchObject({
          result: "done",
          revision: accepted.reply.revision,
          change: { kind: "unchanged" },
        });
        expect(result.page.lastOperation).toBe(intent.operation);
        expect(result.page.clipboard).toEqual({ token: expect.stringMatching(/^[0-9a-f]{32}$/), count: 1 });
        copied = result.page.clipboard;
      }
      if (losing) throw new Error("The successful edit reply was lost.");
      return accepted;
    });
    const read = vi.fn(async (...args: Parameters<RustPort["read"]>) => {
      const page = await port.read(...args);
      return brokenClipboard
        ? { ...page, clipboard: { token: [page.clipboard?.token] as unknown as string, count: 1 } }
        : page;
    });
    try {
      const editor = new Editor({ ...port, submit, read }, undefined, {
        activationOf: () => 1,
        opened: () => {},
        existing: async () => {},
      });
      await editor.open("guitar");
      await enterFret(editor, 5);
      if (saving) expect(await editor.saveDocument()).toBe(true);
      const before = state(editor);
      expect(before.selected).not.toBeNull();
      const basis = draft(editor, "key");
      submit.mockClear();
      read.mockClear();
      const applied = await editor.applyBarContext(basis, { kind: "key", fifths: 3 }, placed);
      if (intervening === "invalid clipboard") {
        expect(applied).toMatchObject({ kind: "uncertain" });
        expect(editor.finishBarContext(basis)).toBe(false);
        expect(state(editor).page).toBe(before.page);
        brokenClipboard = false;
        expect(await editor.checkBarContext(basis)).toEqual({ kind: "applied" });
      } else {
        expect(applied).toEqual({ kind: "applied" });
      }
      expect(submit).toHaveBeenCalledTimes(losing ? 2 : 1);
      const first = submit.mock.calls[0];
      for (const [intent, request] of submit.mock.calls) {
        expect(intent).toBe(first?.[0]);
        expect(request).toBe(first?.[1]);
      }
      expect(read).toHaveBeenCalledTimes(losing || intervening === "invalid clipboard" ? 2 : 1);
      expect(editor.finishBarContext(basis)).toBe(true);
      expect(state(editor).selected).toBe(before.selected);
      expect(currentBar(state(editor)).writtenKey).toBe(3);
      if (saving) {
        // The page can report current content but has no proof of the later Save version.
        expect(state(editor).page.project).toMatchObject({ id: before.page.project?.id, dirty: true });
        expect(await editor.saveDocument()).toBe(true);
        expect(state(editor).page.project?.dirty).toBe(false);
      } else {
        expect(state(editor).page.clipboard).toEqual(copied);
      }
    } finally {
      port.end();
      await port.exited;
      await rm(library, { recursive: true });
    }
  },
);
