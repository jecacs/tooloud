import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { currentCell, currentStop, Editor, type Gesture, selectedNote } from "../src/editor/editor.ts";
import type { Page } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

function state(editor: Editor) {
  const current = editor.state();
  if (!current) throw new Error("No score is open.");
  return current;
}

const digit = (digit: number): Gesture => ({ do: "digit", digit });
const right = { do: "time", by: 1 } as const;
const confirm = { do: "confirm" } as const;
function defer() {
  let resolve!: () => void;
  const promise = new Promise<void>((ready) => {
    resolve = ready;
  });
  return { promise, resolve };
}

function holdNextSubmission() {
  const received = defer();
  const release = defer();
  let hold = false;
  const submit = vi.fn<RustPort["submit"]>(async (intent, page) => {
    const answer = await rust.submit(intent, page);
    if (hold) {
      hold = false;
      received.resolve();
      await release.promise;
    }
    return answer;
  });
  return {
    submit,
    received: received.promise,
    hold: () => {
      hold = true;
    },
    release: release.resolve,
  };
}

function staff(editor: Editor, index: number) {
  const name = state(editor).page.score.parts[index]?.staves[0]?.staff;
  if (!name) throw new Error(`Missing track ${index + 1}.`);
  return name;
}

function bar(editor: Editor, number: number) {
  const point = state(editor).page.score.measures.find((measure) => measure.number === number);
  if (!point) throw new Error(`Missing bar ${number}.`);
  return point;
}

function pitches(editor: Editor, number = 1) {
  const point = bar(editor, number);
  return state(editor).page.score.parts.map((part) =>
    part.staves[0]?.bars
      .find((bar) => bar.measure === point.measure)
      ?.voices[0]?.cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes.map(({ midi }) => midi) : [])),
  );
}

function selectTrack(editor: Editor, name: string) {
  return editor.selectTrack(name, state(editor).page.score);
}

function changeCaret(page: Page, fields: Partial<Page["stops"][number]>): Page {
  return { ...page, stops: page.stops.map((stop, i) => (i === page.caret ? { ...stop, ...fields } : stop)) };
}

function clickAt(editor: Editor, number: number, onset: string) {
  const { page } = state(editor);
  return editor.perform({
    do: "click",
    click: {
      score: page.score,
      staff: page.staff,
      measure: bar(editor, number).measure,
      onset,
      view: "tab",
      inside: null,
      string: 1,
      place: null,
      note: null,
    },
  });
}

test("an activation for the already active bar succeeds; the same bar from an old session fails", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  const { page } = state(editor);
  const bar = currentStop(state(editor));
  await expect(editor.goToMeasure(bar, page.score)).resolves.toBe(true);

  await editor.open("guitar");
  await expect(editor.goToMeasure(bar, page.score)).resolves.toBe(false);
  expect(state(editor).page.score.session).not.toBe(page.score.session);
});

test("the second guitar's TAB and staff keep one note and one history across track switches", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  const first = staff(editor, 0);
  const second = staff(editor, 1);
  const original = selectedNote(state(editor));
  const { revision } = state(editor).page.score;
  await expect(selectTrack(editor, second)).resolves.toBe(true);
  const note = selectedNote(state(editor))?.note;
  expect(note).toBeTruthy();
  expect(note).not.toBe(original?.note);
  expect(state(editor).page).toMatchObject({ canUndo: false, canRedo: false, score: { revision } });

  await editor.perform(digit(2));
  await editor.perform(confirm);
  expect(selectedNote(state(editor))).toMatchObject({ note, midi: 66, stop: { string: 1, fret: 2 } });
  const { page } = state(editor);
  const { measure, onset } = currentStop(state(editor));
  await editor.perform({
    do: "click",
    click: {
      score: page.score,
      staff: second,
      measure,
      onset,
      view: "staff",
      inside: null,
      string: null,
      place: null,
      note: note ?? null,
    },
  });
  await editor.perform({ do: "semitone", by: 1 });
  expect(selectedNote(state(editor))).toMatchObject({ note, midi: 67, stop: { string: 1, fret: 3 } });
  expect(pitches(editor)).toEqual([[64], [67, 64]]);

  await expect(selectTrack(editor, first)).resolves.toBe(true);
  expect(selectedNote(state(editor))?.note).toBe(original?.note);
  await editor.perform({ do: "undo" });
  expect(state(editor).page.staff).toBe(second);
  expect(selectedNote(state(editor))?.note).toBe(note);
  expect(pitches(editor)).toEqual([[64], [66, 64]]);
  await editor.perform({ do: "redo" });
  expect(selectedNote(state(editor))?.note).toBe(note);
  expect(pitches(editor)).toEqual([[64], [67, 64]]);
});

test("cross-track Undo follows the restored note's actual string and the next digit edits it", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  const first = staff(editor, 0);
  const second = staff(editor, 1);
  await expect(selectTrack(editor, second)).resolves.toBe(true);
  const note = selectedNote(state(editor))?.note;
  await editor.perform({ do: "string", by: 1 });
  expect(selectedNote(state(editor))).toMatchObject({ note, midi: 64, stop: { string: 2, fret: 5 } });
  await editor.perform(digit(7));
  expect(pitches(editor)).toEqual([[64], [66, 64]]);

  await expect(selectTrack(editor, first)).resolves.toBe(true);
  await editor.perform({ do: "line", by: 1 });
  expect(state(editor)).toMatchObject({ page: { staff: first }, string: 1 });
  await editor.perform({ do: "undo" });
  expect(state(editor)).toMatchObject({ page: { staff: second }, selected: note, string: 2 });
  expect(selectedNote(state(editor))).toMatchObject({ note, midi: 64, stop: { string: 2, fret: 5 } });
  await editor.perform(digit(8));
  expect(selectedNote(state(editor))).toMatchObject({ note, midi: 67, stop: { string: 2, fret: 8 } });
  expect(pitches(editor)).toEqual([[64], [67, 64]]);
});

test.each([
  { reason: "a neighboring gap cell", alter: (page: Page) => changeCaret(page, { cell: 1 }) },
  { reason: "a position outside the cell", alter: (page: Page) => changeCaret(page, { within: 2 }) },
  { reason: "a negative position", alter: (page: Page) => changeCaret(page, { within: -0.5 }) },
  {
    reason: "a coordinate past the gap's end",
    alter: (page: Page) => ({
      ...page,
      stops: page.stops.map((stop, i) => (i === page.caret + 1 ? { ...stop, onset: "9/4", within: 0.5 } : stop)),
    }),
  },
  {
    reason: "a missing event",
    alter: (page: Page) => ({
      ...page,
      caret: page.caret - 1,
      stops: page.stops.filter((stop) => stop.number !== 1 || stop.onset !== "1"),
    }),
  },
  { reason: "a truncated window", alter: (page: Page) => ({ ...page, stops: page.stops.slice(0, page.caret + 1) }) },
  {
    reason: "a skipped bar",
    alter: (page: Page) => ({ ...page, stops: page.stops.filter((stop) => stop.number !== 3) }),
  },
  { reason: "an incomplete last bar", alter: (page: Page) => ({ ...page, stops: page.stops.slice(0, -1) }) },
  {
    reason: "a duplicate stop",
    alter: (page: Page) => ({ ...page, stops: [...page.stops.slice(0, -1), ...page.stops.slice(-2)] }),
  },
  {
    reason: "backward stops",
    alter: (page: Page) => ({ ...page, stops: [...page.stops.slice(0, -2), ...page.stops.slice(-2).reverse()] }),
  },
])("map activation rejects $reason, fences its digit, and permits a fresh navigation", async ({ alter }) => {
  let malformed = true;
  const submit = vi.fn(rust.submit);
  const editor = new Editor({
    ...rust,
    submit,
    read: async (session, request) => {
      const page = await rust.read(session, request);
      return malformed ? alter(page) : page;
    },
  });
  await editor.open("guitarDuo");
  const before = state(editor);
  const second = staff(editor, 1);
  const point = bar(editor, 2);
  const refused = editor.goToMeasure(point, before.page.score, second);
  const dependent = editor.perform(digit(7));
  await expect(refused).resolves.toBe(false);
  await dependent;
  expect(submit).not.toHaveBeenCalled();
  expect(state(editor).page).toBe(before.page);
  expect(state(editor)).toMatchObject({ caret: before.caret, selected: before.selected });

  malformed = false;
  await expect(editor.goToMeasure(point, before.page.score, second)).resolves.toBe(true);
  await editor.perform(digit(7));
  expect(submit).toHaveBeenCalledOnce();
  expect(pitches(editor, 2)).toEqual([[], [71]]);
});

test.each(["cached", "present but empty", "omitted", "current"] as const)(
  "navigation preserves session metadata with a %s reply",
  async (variant) => {
    let cached: Page | null = null;
    let current: Page | null = null;
    const editor = new Editor({
      ...rust,
      project: async (request) => {
        expect(request.action).toBe("save");
        return { kind: "saved", project: { id: "7", dirty: false }, version: "a".repeat(48) };
      },
      read: async (session, request) => {
        const page = await rust.read(session, request);
        if (variant === "present but empty") {
          return { ...page, clipboard: null, project: null, canUndo: false, canRedo: true, lastOperation: null };
        }
        if (variant === "omitted") {
          const { clipboard: _clipboard, project: _project, ...withoutMetadata } = page;
          return { ...withoutMetadata, canUndo: false, canRedo: true, lastOperation: null };
        }
        const metadata = variant === "cached" ? cached : current;
        if (!metadata) throw new Error("Missing test metadata.");
        return { ...metadata, staff: page.staff, voice: page.voice, stops: page.stops, caret: page.caret };
      },
    });
    await editor.open("guitarDuo");
    await editor.perform(digit(5));
    await editor.bars("copy");
    cached = state(editor).page;
    await editor.bars("copy");
    await editor.saveProject();
    current = state(editor).page;
    const project = editor.project();
    expect(cached.clipboard?.token).not.toBe(current.clipboard?.token);
    expect(current).toMatchObject({ project: { id: "7", dirty: false }, canUndo: true, canRedo: false });
    expect(current.lastOperation).toBeTruthy();

    await expect(selectTrack(editor, staff(editor, 1))).resolves.toBe(true);
    const { staff: _staff, voice: _voice, stops: _stops, caret: _caret, ...metadata } = state(editor).page;
    expect(metadata).toMatchObject({
      score: current.score,
      project: current.project,
      clipboard: current.clipboard,
      lastOperation: current.lastOperation,
      canUndo: current.canUndo,
      canRedo: current.canRedo,
    });
    expect(editor.project()).toBe(project);
  },
);

test("a Rust read that omits an empty clipboard preserves the compatibility null on the current page", async () => {
  const read = vi.fn<RustPort["read"]>(async (session, request) => {
    const reply = await rust.read(session, request);
    expect(reply).not.toHaveProperty("clipboard");
    return reply;
  });
  const editor = new Editor({
    ...rust,
    open: async (...args) => ({ ...(await rust.open(...args)), clipboard: null }),
    read,
  });
  await editor.open("guitarDuo");
  const source = state(editor).page;
  expect(source.clipboard).toBeNull();
  expect(await selectTrack(editor, staff(editor, 1))).toBe(true);
  expect(read).toHaveBeenCalledOnce();
  expect(state(editor).page.clipboard).toBeNull();
  expect(state(editor).page.score).toEqual(source.score);
});

test("a delayed track read orders later keys and fences a sheet click from the previous part", async () => {
  const reading = defer();
  const release = defer();
  const editor = new Editor({
    ...rust,
    read: async (session, request) => {
      reading.resolve();
      await release.promise;
      return rust.read(session, request);
    },
  });
  await editor.open("guitarDuo");
  const before = state(editor);
  const { staff: first, score } = before.page;
  const { measure, onset } = currentStop(before);
  const second = staff(editor, 1);
  const activation = selectTrack(editor, second);
  await reading.promise;
  const edit = editor.perform(digit(5));
  void editor.perform({
    do: "click",
    click: {
      score,
      staff: first,
      measure,
      onset,
      view: "tab",
      inside: null,
      string: 1,
      place: null,
      note: before.selected,
    },
  });
  void editor.perform(digit(7));
  release.resolve();
  await expect(activation).resolves.toBe(true);
  await edit;
  await editor.idle();
  expect(state(editor).page.staff).toBe(second);
  expect(pitches(editor)).toEqual([[64], [69, 64]]);
  expect(BigInt(state(editor).page.score.revision)).toBe(BigInt(score.revision) + 1n);
});

test.each([
  {
    reason: "transport failure",
    alter: () => {
      throw new Error("read failed");
    },
  },
  { reason: "wrong session", alter: (page: Page) => ({ ...page, score: { ...page.score, session: "old" } }) },
  { reason: "older revision", alter: (page: Page) => ({ ...page, score: { ...page.score, revision: "0" } }) },
  { reason: "newer revision", alter: (page: Page) => ({ ...page, score: { ...page.score, revision: "2" } }) },
  { reason: "wrong staff", alter: (page: Page) => ({ ...page, staff: page.score.parts[0]?.staves[0]?.staff ?? "" }) },
  { reason: "wrong onset", alter: (page: Page) => ({ ...page, caret: page.caret + 1 }) },
  {
    reason: "wrong cell",
    alter: (page: Page) => ({ ...page, stops: page.stops.map((stop) => ({ ...stop, cell: -1 })) }),
  },
])("a delayed read with $reason refuses the switch and its dependent keyboard input", async ({ alter }) => {
  const reading = defer();
  const release = defer();
  const submit = vi.fn(rust.submit);
  const editor = new Editor({
    ...rust,
    submit,
    read: async (session, request) => {
      reading.resolve();
      await release.promise;
      return alter(await rust.read(session, request));
    },
  });
  await editor.open("guitarDuo");
  const before = state(editor);
  const activation = selectTrack(editor, staff(editor, 1));
  await reading.promise;
  const edit = editor.perform(digit(7));
  release.resolve();
  await expect(activation).resolves.toBe(false);
  await edit;
  expect(submit).not.toHaveBeenCalled();
  expect(state(editor)).toMatchObject({ page: before.page, caret: before.caret, selected: before.selected });
});

test("rapid track activations report their own outcomes and the later verified map cell gets the keys", async () => {
  const reading = defer();
  const release = defer();
  const editor = new Editor({
    ...rust,
    read: async (session, request) => {
      if (request.caret?.onset === "0") {
        reading.resolve();
        await release.promise;
      }
      return rust.read(session, request);
    },
  });
  await editor.open("guitarDuo");
  const { score } = state(editor).page;
  const first = staff(editor, 0);
  const second = staff(editor, 1);
  const switching = editor.selectTrack(second, score);
  await reading.promise;
  const following = editor.goToMeasure(bar(editor, 2), score, first);
  const edit = editor.perform(digit(7));
  release.resolve();
  await expect(Promise.all([switching, following])).resolves.toEqual([true, true]);
  await edit;
  expect(state(editor).page.staff).toBe(first);
  expect(currentStop(state(editor))).toMatchObject({ number: 2, onset: "0" });
  expect(pitches(editor, 2)).toEqual([[71], []]);
});

test.each([true, false])("a waiting fret is submitted once on the prior track (accepted=%s)", async (accepted) => {
  const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
    if (accepted) return rust.submit(intent, request);
    return {
      page: await rust.read(intent.session, request),
      reply: { result: "refused", refusal: { reason: "denied", message: "Edit refused.", choices: [] } },
    };
  });
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitarDuo");
  const first = staff(editor, 0);
  const second = staff(editor, 1);
  await editor.perform(digit(2));
  expect(state(editor).typed).toBe("2");
  const movement = selectTrack(editor, second);
  const next = editor.perform(digit(7));
  await expect(movement).resolves.toBe(accepted);
  await next;
  expect(state(editor).page.staff).toBe(accepted ? second : first);
  expect(pitches(editor)).toEqual(accepted ? [[66], [71, 64]] : [[64], [64, 64]]);
  expect(submit.mock.calls.map(([, request]) => request.staff)).toEqual(accepted ? [first, second] : [first]);
});

test("a fingering question stops a waiting activation and survives a second request to switch", async () => {
  const submitting = defer();
  const release = defer();
  const editor = new Editor({
    ...rust,
    submit: async (intent, request) => {
      submitting.resolve();
      await release.promise;
      return rust.submit(intent, request);
    },
  });
  await editor.open("guitarDuo");
  const first = staff(editor, 0);
  const second = staff(editor, 1);
  await editor.perform({ do: "view", view: "staff" });
  void editor.perform({ do: "letter", letter: "C" });
  await submitting.promise;
  const switching = selectTrack(editor, second);
  release.resolve();
  await expect(switching).resolves.toBe(false);
  await expect(selectTrack(editor, second)).resolves.toBe(false);
  await expect(selectTrack(editor, first)).resolves.toBe(false);
  expect(state(editor)).toMatchObject({ page: { staff: first }, problem: { kind: "choose" } });
  await editor.perform({ do: "cancel" });
  expect(state(editor).page.staff).toBe(first);
  expect(pitches(editor)).toEqual([[64], [64, 64]]);
  await expect(selectTrack(editor, second)).resolves.toBe(true);
});

test("switching honors the exact onset in a gap and finds the start of a sustaining note", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  const first = staff(editor, 0);
  const second = staff(editor, 1);
  await editor.perform({ do: "base", base: "whole" });
  await expect(selectTrack(editor, second)).resolves.toBe(true);
  await editor.perform(right);
  expect(currentStop(state(editor)).onset).toBe("1");
  await expect(selectTrack(editor, first)).resolves.toBe(true);
  expect(currentStop(state(editor)).onset).toBe("0");

  await editor.perform({ do: "bar", by: 1 });
  await editor.perform({ do: "base", base: "eighth" });
  await editor.perform(right);
  await editor.perform({ do: "base", base: "quarter" });
  expect(currentStop(state(editor)).onset).toBe("1/2");
  await expect(selectTrack(editor, second)).resolves.toBe(true);
  expect(currentStop(state(editor))).toMatchObject({ number: 2, onset: "1/2", event: null });
});

test("switching accepts a dotted input grid with stops inside and across projected gap cells", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  await editor.perform({ do: "goto", bar: 2 });
  await editor.perform({ do: "dot" });
  await editor.perform(right);
  expect(currentStop(state(editor))).toMatchObject({ onset: "3/2", within: 0.5 });
  await expect(selectTrack(editor, staff(editor, 1))).resolves.toBe(true);
  expect(currentStop(state(editor))).toMatchObject({ onset: "3/2", within: 0.5 });
  await editor.perform(right);
  expect(currentStop(state(editor))).toMatchObject({ onset: "3", within: 0 });
});

test.each([
  { variant: "swapped coordinates", within: [0.75, 0.25], accepted: false },
  { variant: "monotonic coordinate drift", within: [0.375, 0.75], accepted: false },
  { variant: "untouched geometry", within: [0.25, 0.75], accepted: true },
  { variant: "floating-point rounding", within: [0.25 + Number.EPSILON, 0.75], accepted: true },
])("map activation with $variant fences writes unless the geometry matches", async ({ within, accepted }) => {
  let switching = false;
  const submit = vi.fn(rust.submit);
  const editor = new Editor({
    ...rust,
    submit,
    read: async (session, request) => {
      const page = await rust.read(session, request);
      if (!switching) return page;
      const stops = page.stops.map((stop) => {
        if (stop.number !== 2 || stop.cell !== 0) return stop;
        if (stop.onset === "1/4") return { ...stop, within: within[0] ?? stop.within };
        if (stop.onset === "3/4") return { ...stop, within: within[1] ?? stop.within };
        return stop;
      });
      return { ...page, stops };
    },
  });
  await editor.open("guitarDuo");
  await editor.perform({ do: "goto", bar: 2 });
  await editor.perform({ do: "base", base: "sixteenth" });
  const before = state(editor);
  switching = true;
  const activating = editor.goToMeasure(bar(editor, 2), before.page.score, staff(editor, 1));
  const dependent = editor.perform(digit(7));
  await expect(activating).resolves.toBe(accepted);
  await dependent;
  if (accepted) {
    expect(submit).toHaveBeenCalledOnce();
    expect(pitches(editor, 2)).toEqual([[], [71]]);
  } else {
    expect(submit).not.toHaveBeenCalled();
    expect(state(editor).page).toBe(before.page);
    expect(state(editor)).toMatchObject({ caret: before.caret, selected: before.selected });
  }
});

test.each([
  { onset: "144115188075855873/144115188075855872", within: 2 ** -57 },
  { onset: "288230376151711743/144115188075855872", within: 1 - Number.EPSILON / 2 },
])("a kept onset $onset retains Rust's geometry near a cell boundary", async ({ onset, within }) => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  await clickAt(editor, 2, onset);
  expect(currentStop(state(editor))).toMatchObject({ cell: 1, onset, within });
  await expect(selectTrack(editor, staff(editor, 1))).resolves.toBe(true);
  expect(currentStop(state(editor))).toMatchObject({ cell: 1, onset, within });
});

test.each([true, false])(
  "navigation preserves a short terminal gap (other voice supplies its end: %s)",
  async (knownEnd) => {
    let drifting = false;
    const editor = new Editor({
      ...rust,
      open: async (choice, request) => {
        const { score } = await rust.open(choice, request);
        const measure = score.measures[1]?.measure;
        if (!measure) throw new Error("Missing test measure.");
        const tracks = knownEnd ? score.parts.slice(1) : score.parts;
        const edits = tracks.map(({ staves }) => {
          const staff = staves[0]?.staff;
          if (!staff) throw new Error("Missing test staff.");
          return {
            do: "insertRest",
            at: { staff, voice: 1, measure, onset: "393212/131071" },
            value: { base: "quarter", dots: 0, tuplet: null },
          } as const;
        });
        const answer = await rust.submit(
          {
            session: score.session,
            expected: score.revision,
            operation: "a".repeat(32),
            action: { do: "edit", edits },
          },
          request,
        );
        expect(answer.reply.result).toBe("done");
        return answer.page;
      },
      read: async (session, request) => {
        const page = await rust.read(session, request);
        return drifting ? changeCaret(page, { within: 0.75 }) : page;
      },
    });
    await editor.open("guitarDuo");
    const onset = "1048567/262142";
    await clickAt(editor, 2, onset);
    const before = state(editor);
    const second = staff(editor, 1);
    if (knownEnd) {
      drifting = true;
      await expect(selectTrack(editor, second)).resolves.toBe(false);
      expect(state(editor).page).toBe(before.page);
      drifting = false;
    }
    await expect(selectTrack(editor, second)).resolves.toBe(true);
    expect(currentCell(state(editor))).toMatchObject({
      kind: "space",
      value: { base: "hundredTwentyEighth", dots: 0, tuplet: null },
    });
    expect(currentStop(state(editor))).toMatchObject({ onset, within: 0.5 });
  },
);

test("a range across windows survives switching, while its old confirmation expires", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  const second = staff(editor, 1);
  await editor.perform({ do: "goto", bar: 16 });
  await editor.perform({ do: "extendBars", by: 1 });
  const { range, page } = state(editor);
  expect(range).toMatchObject({ anchor: { number: 16 }, focus: { number: 17 } });
  await editor.bars("delete");
  const decision = state(editor).barDecision;
  if (!decision) throw new Error("Missing multi-track confirmation.");
  expect(decision.message).toContain("all tracks");
  await expect(selectTrack(editor, second)).resolves.toBe(true);
  expect(state(editor).barDecision).toBeNull();
  expect(state(editor).range).toBe(range);
  expect(currentStop(state(editor)).number).toBe(17);
  await editor.resolveBars(true, decision);
  expect(state(editor).page.score.revision).toBe(page.score.revision);
  expect(state(editor).page.score.measureCount).toBe(20);
});

test("track 2 uses its own fret limit and survives a reopen with the same track labels", async () => {
  const withShortNeck = (page: Page): Page => ({
    ...page,
    score: {
      ...page.score,
      parts: page.score.parts.map((part, i) =>
        i === 0 && part.instrument.kind === "fretted"
          ? { ...part, instrument: { ...part.instrument, highestFret: 9 } }
          : part,
      ),
    },
  });
  const editor = new Editor({ ...rust, open: async (score, page) => withShortNeck(await rust.open(score, page)) });
  await editor.open("guitarDuo");
  const previous = state(editor).page.score;
  const second = staff(editor, 1);
  await expect(selectTrack(editor, second)).resolves.toBe(true);
  await editor.perform(digit(2));
  expect(state(editor).typed).toBe("2");
  await editor.perform(digit(2));
  expect(selectedNote(state(editor))).toMatchObject({ stop: { string: 1, fret: 22 } });
  await editor.perform(digit(2));
  await editor.perform(digit(3));
  expect(state(editor).problem?.kind).toBe("refused");
  expect(selectedNote(state(editor))).toMatchObject({ stop: { string: 1, fret: 22 } });

  await editor.open("guitarDuo");
  await expect(editor.selectTrack(second, previous)).resolves.toBe(false);
  await expect(selectTrack(editor, staff(editor, 1))).resolves.toBe(true);
  expect(state(editor).page.score.session).not.toBe(previous.session);
  expect(pitches(editor)).toEqual([[64], [64, 64]]);
});

test("an earlier edit fences an activation from the old revision and its delayed keys", async () => {
  const submitting = defer();
  const release = defer();
  const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
    submitting.resolve();
    await release.promise;
    return rust.submit(intent, request);
  });
  const read = vi.fn(rust.read);
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitarDuo");
  const first = staff(editor, 0);
  const editing = editor.perform(digit(5));
  await submitting.promise;
  const switching = selectTrack(editor, staff(editor, 1));
  const delayed = editor.perform(digit(7));
  release.resolve();
  await expect(switching).resolves.toBe(false);
  await Promise.all([editing, delayed]);
  expect(submit).toHaveBeenCalledOnce();
  expect(read).not.toHaveBeenCalled();
  expect(state(editor).page.staff).toBe(first);
  expect(pitches(editor)).toEqual([[69], [64, 64]]);
});

test("a same-revision track change keeps the active preview running", async () => {
  const dispose = vi.fn();
  const preview = vi.fn(async () => {
    throw new Error("This test uses a recording player.");
  });
  const editor = new Editor({ ...rust, preview }, (_prepare, changed) => ({
    play: async () => changed({ phase: "playing", bar: 1, progress: 0, message: null }),
    dispose,
  }));
  await editor.open("guitarDuo");
  await editor.play();
  await expect(selectTrack(editor, staff(editor, 1))).resolves.toBe(true);
  expect(editor.playback().phase).toBe("playing");
  expect(dispose).not.toHaveBeenCalled();
  editor.stopPlayback();
  expect(dispose).toHaveBeenCalledOnce();
});

test.each([
  { steps: 1, queueUndo: false },
  { steps: 2, queueUndo: false },
  { steps: 2, queueUndo: true },
])(
  "held edit followed by $steps relative moves and a window-bound rest (Undo queued: $queueUndo)",
  async ({ steps, queueUndo }) => {
    const pending = holdNextSubmission();
    const editor = new Editor({ ...rust, submit: pending.submit });
    await editor.open("guitarDuo");
    await editor.perform({ do: "goto", bar: 15 });
    const { score } = state(editor).page;

    pending.hold();
    void editor.perform(digit(7), score);
    await pending.received;
    for (let move = 0; move < steps; move += 1) void editor.perform({ do: "bar", by: 1 }, score);
    void editor.perform({ do: "rest" }, score);
    if (queueUndo) void editor.perform({ do: "undo" }, score);
    pending.release();
    await editor.idle();

    expect(currentStop(state(editor)).number).toBe(15 + steps);
    expect(currentCell(state(editor)).kind).toBe(steps === 1 ? "rest" : "space");
    expect(pitches(editor, 15)[0]).toEqual([71]);
    expect(pending.submit).toHaveBeenCalledTimes(steps === 1 ? 2 : 1);
    if (steps === 2) {
      await editor.perform({ do: "rest" }, state(editor).page.score);
      expect(currentCell(state(editor)).kind).toBe("rest");
      expect(pending.submit).toHaveBeenCalledTimes(2);
    }
  },
);

test.each([
  { steps: 1, queueUndo: false },
  { steps: 2, queueUndo: false },
  { steps: 2, queueUndo: true },
])("rest behind $steps advances and First Bar (Undo queued: $queueUndo)", async ({ steps, queueUndo }) => {
  const pending = holdNextSubmission();
  const editor = new Editor({ ...rust, submit: pending.submit });
  await editor.open("guitarDuo");
  const original = selectedNote(state(editor))?.note;
  await editor.perform({ do: "goto", bar: 15 });
  const { score } = state(editor).page;
  const windowStarts = [1];
  const stop = editor.subscribe(() => {
    const first = state(editor).page.score.measures[0]?.number;
    if (first !== undefined && first !== windowStarts.at(-1)) windowStarts.push(first);
  });

  pending.hold();
  void editor.perform(digit(7), score);
  await pending.received;
  for (let move = 0; move < steps; move += 1) void editor.perform({ do: "bar", by: 1 }, score);
  void editor.perform({ do: "goto", bar: 1 }, score);
  void editor.perform({ do: "rest" }, score);
  if (queueUndo) void editor.perform({ do: "undo" }, score);
  pending.release();
  await editor.idle();
  stop();

  expect(currentStop(state(editor)).number).toBe(1);
  expect(state(editor).page.score.measures).toEqual(score.measures);
  expect(windowStarts).toEqual(steps === 1 ? [1] : [1, 5, 1]);
  expect(pending.submit).toHaveBeenCalledTimes(steps === 1 ? 2 : 1);
  expect(pitches(editor, 15)).toEqual([[71], []]);
  if (steps === 2) {
    expect(selectedNote(state(editor))).toMatchObject({ note: original, midi: 64 });
    expect(pitches(editor)).toEqual([[64], [64, 64]]);
    await editor.perform({ do: "rest" }, state(editor).page.score);
    expect(pending.submit).toHaveBeenCalledTimes(2);
  }
  expect(currentCell(state(editor)).kind).toBe("rest");
  expect(pitches(editor)).toEqual([[], [64, 64]]);
});

test("an admitted edit delayed until after score replacement leaves the replacement untouched", async () => {
  const pending = holdNextSubmission();
  const editor = new Editor({ ...rust, submit: pending.submit });
  await editor.open("guitarDuo");
  const { score } = state(editor).page;
  pending.hold();
  void editor.perform(digit(5), score);
  await pending.received;
  const opening = editor.open("guitarDuo");
  const delayed = editor.perform({ do: "rest" }, score);
  pending.release();
  await opening;
  await delayed;

  expect(state(editor).page.score.session).not.toBe(score.session);
  expect(pitches(editor)).toEqual([[64], [64, 64]]);
  expect(pending.submit).toHaveBeenCalledOnce();
  await editor.perform({ do: "rest" }, state(editor).page.score);
  expect(currentCell(state(editor)).kind).toBe("rest");
  expect(pending.submit).toHaveBeenCalledTimes(2);
});

test("a stale confirm cannot settle the replacement score's pending fret", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  const old = state(editor).page.score;
  await editor.open("guitarDuo");
  const { page } = state(editor);
  await editor.perform(digit(2), page.score);
  await editor.perform(confirm, old);
  expect(state(editor)).toMatchObject({ typed: "2", page });
  expect(pitches(editor)).toEqual([[64], [64, 64]]);
  await editor.perform(confirm, page.score);
  expect(state(editor).typed).toBe("");
  expect(pitches(editor)).toEqual([[66], [64, 64]]);
});

test("range erasure from the keyboard still clears the selected bar across tracks", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  const point = bar(editor, 1);
  const { score } = state(editor).page;
  await editor.selectBars(point, point, score);
  await editor.perform({ do: "eraseDigit" }, score);
  expect(pitches(editor)).toEqual([[], []]);
  expect(state(editor).page.canUndo).toBe(true);
});

test("a window-bound rest behind cross-track Undo cannot write to the newly active track", async () => {
  const pending = holdNextSubmission();
  const editor = new Editor({ ...rust, submit: pending.submit });
  await editor.open("guitarDuo");
  const first = staff(editor, 0);
  const second = staff(editor, 1);
  await expect(selectTrack(editor, second)).resolves.toBe(true);
  await editor.perform(digit(5));
  await expect(selectTrack(editor, first)).resolves.toBe(true);
  const { score } = state(editor).page;

  pending.hold();
  void editor.perform({ do: "undo" }, score);
  await pending.received;
  const delayed = editor.perform({ do: "rest" }, score);
  pending.release();
  await delayed;

  expect(state(editor).page).toMatchObject({ staff: second, canRedo: true, score: { measures: score.measures } });
  expect(pitches(editor)).toEqual([[64], [64, 64]]);
  expect(pending.submit.mock.calls.map(([intent]) => intent.action.do)).toEqual(["edit", "undo"]);
  await editor.perform({ do: "rest" }, state(editor).page.score);
  expect(currentCell(state(editor)).kind).toBe("rest");
  expect(pitches(editor)).toEqual([[64], [64]]);
});

test("two queued Undo actions across tracks cannot make a former sheet edit current again", async () => {
  const pending = holdNextSubmission();
  const editor = new Editor({ ...rust, submit: pending.submit });
  await editor.open("guitarDuo");
  const first = staff(editor, 0);
  const second = staff(editor, 1);
  const original = selectedNote(state(editor))?.note;
  await editor.perform(digit(5));
  await expect(selectTrack(editor, second)).resolves.toBe(true);
  await editor.perform(digit(6));
  await expect(selectTrack(editor, first)).resolves.toBe(true);
  const { score } = state(editor).page;
  const tracks = [first];
  const stop = editor.subscribe(() => {
    const { staff } = state(editor).page;
    if (staff !== tracks.at(-1)) tracks.push(staff);
  });

  pending.hold();
  void editor.perform({ do: "undo" }, score);
  await pending.received;
  void editor.perform({ do: "undo" }, score);
  const delayed = editor.perform({ do: "rest" }, score);
  pending.release();
  await delayed;
  stop();

  expect(tracks).toEqual([first, second, first]);
  expect(state(editor).page).toMatchObject({ staff: first, canRedo: true, score: { measures: score.measures } });
  expect(pending.submit.mock.calls.map(([intent]) => intent.action.do)).toEqual(["edit", "edit", "undo", "undo"]);
  expect(selectedNote(state(editor))).toMatchObject({ note: original, midi: 64 });
  expect(pitches(editor)).toEqual([[64], [64, 64]]);
  await editor.perform({ do: "rest" }, state(editor).page.score);
  expect(pending.submit).toHaveBeenCalledTimes(5);
  expect(pitches(editor)).toEqual([[], [64, 64]]);
});

test("an admitted rest follows a queued staff click within the same piano part", async () => {
  const editor = new Editor(rust);
  await editor.open("piano");
  const { score } = state(editor).page;
  const target = score.parts[0]?.staves[1]?.staff;
  if (!target) throw new Error("Missing second piano staff.");
  void editor.perform({
    do: "click",
    click: {
      score,
      staff: target,
      measure: bar(editor, 1).measure,
      onset: "0",
      view: "staff",
      inside: null,
      string: null,
      place: 2,
      note: null,
    },
  });
  await editor.perform({ do: "rest" }, score);
  expect(state(editor).page.staff).toBe(target);
  expect(currentCell(state(editor)).kind).toBe("rest");
});
