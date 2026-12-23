import { afterEach, beforeEach, expect, test } from "vitest";
import { currentStop, Editor, type Gesture, selectedNote } from "../src/editor/editor.ts";
import type { Submitted } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

function defer<T>(): { promise: Promise<T>; resolve: (value: T) => void } {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((settle) => {
    resolve = settle;
  });
  return { promise, resolve };
}

const digit = (digit: number): Gesture => ({ do: "digit", digit });
const right = { do: "time", by: 1 } as const;
const undo = { do: "undo" } as const;
const cancel = { do: "cancel" } as const;
const pitchView = { do: "view", view: "staff" } as const;
const pitchC = { do: "letter", letter: "C" } as const;
const quarter = { base: "quarter", dots: 0, tuplet: null } as const;
const perform = async (editor: Editor, ...gestures: Gesture[]) => {
  for (const gesture of gestures) void editor.perform(gesture);
  await editor.idle();
};
const state = (editor: Editor) => {
  const now = editor.state();
  if (!now) throw new Error("Editor has no page");
  return now;
};
const sounding = (editor: Editor) =>
  state(editor)
    .page.score.parts[0]?.staves[0]?.bars.flatMap((bar) => bar.voices[0]?.cells ?? [])
    .filter((cell) => cell.kind === "notes")
    .map((cell) => [cell.onset, cell.notes.map((note) => note.stop)]);

test("keys after a click in the old score during a reopen do not write to the new score", async () => {
  const opening = defer<void>();
  const continueOpening = defer<void>();
  let delay = false;
  const editor = new Editor({
    ...rust,
    open: async (score, page) => {
      if (delay) {
        opening.resolve();
        await continueOpening.promise;
      }
      return rust.open(score, page);
    },
  });
  await editor.open("guitar");
  const { page: old } = state(editor);
  const beat = old.stops.find((stop) => stop.number === 3 && stop.onset === "1");
  if (!beat) throw new Error("missing beat");
  delay = true;
  const reopen = editor.open("guitar");
  await opening.promise;
  expect(state(editor).score).toBe("guitar");
  void editor.perform({
    do: "click",
    click: {
      score: old.score,
      view: "tab",
      staff: old.staff,
      measure: beat.measure,
      onset: beat.onset,
      inside: null,
      string: 4,
      place: null,
      note: null,
    },
  });
  void editor.perform(digit(7));
  continueOpening.resolve();
  await reopen;
  await editor.idle();
  expect(state(editor).page.score.session).not.toBe(old.score.session);
  expect(sounding(editor)).toEqual([]);
  expect(state(editor).page.score.revision).toBe("0");
});

test("a queued cursor move before Undo cannot let it remove the earlier note after cancelling a choice", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  await perform(editor, digit(5), right, pitchView, pitchC, right, undo);
  expect(state(editor)).toMatchObject({ problem: { kind: "choose" }, waiting: 2 });
  await perform(editor, cancel);
  expect(sounding(editor)).toEqual([["0", [{ string: 1, fret: 5 }]]]);
  expect(state(editor).page.score.revision).toBe("1");
  expect(currentStop(state(editor)).onset).toBe("2");
});

test("Undo can take back a different edit made by another waiting key", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  await perform(editor, digit(5), right, pitchView, pitchC, right, digit(7), undo);
  expect(state(editor)).toMatchObject({ problem: { kind: "choose" }, waiting: 3 });
  await perform(editor, cancel);
  expect(sounding(editor)).toEqual([["0", [{ string: 1, fret: 5 }]]]);
  expect(state(editor).page).toMatchObject({ score: { revision: "3" }, canRedo: true });
  expect(currentStop(state(editor)).onset).toBe("2");
});

test("Undo typed before a refusal waits for a new edit or a deliberate Undo", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  await perform(editor, digit(0), right, digit(2), digit(3), undo);
  expect(sounding(editor)).toEqual([["0", [{ string: 1, fret: 0 }]]]);
  expect(state(editor)).toMatchObject({
    problem: { kind: "refused" },
    page: { score: { revision: "1" }, canRedo: false },
  });
  await perform(editor, undo);
  expect(sounding(editor)).toEqual([]);
  expect(state(editor).page).toMatchObject({ score: { revision: "2" }, canRedo: true });
});

test.each([
  { starting: "an existing", outsideEdit: "replace", anchor: false, dismiss: false },
  { starting: "a new", outsideEdit: "replace", anchor: false, dismiss: false },
  { starting: "an existing", outsideEdit: "replace", anchor: true, dismiss: false },
  { starting: "an existing", outsideEdit: "change", anchor: false, dismiss: false },
  { starting: "an existing", outsideEdit: "replace", anchor: false, dismiss: true },
  { starting: "a new", outsideEdit: "none", anchor: false, dismiss: true },
])(
  "after a lost reply for $starting note with outside edit=$outsideEdit, click=$anchor and Escape=$dismiss",
  async ({ starting, outsideEdit, anchor, dismiss }) => {
    const committed = defer<Submitted>();
    const releaseRetry = defer<void>();
    let loseAnswer = false;
    let loseRetries = false;
    const editor = new Editor({
      ...rust,
      submit: async (intent, request) => {
        const answer = await rust.submit(intent, request);
        if (loseAnswer) {
          loseAnswer = false;
          loseRetries = dismiss;
          committed.resolve(answer);
          await releaseRetry.promise;
          throw new Error("reply lost");
        }
        if (loseRetries) throw new Error("reply lost again");
        return answer;
      },
    });
    await editor.open("guitar");
    if (starting === "an existing") await perform(editor, digit(0));
    const original = state(editor);
    const { staff, voice, score } = original.page;
    const { measure, onset } = currentStop(original);
    const at = { staff, voice, measure, onset };
    const stop = { string: 1, fret: 9 };
    loseAnswer = true;
    void editor.perform(digit(5));
    const { reply } = await committed.promise;
    if (reply.result !== "done" || reply.change.kind !== "edited") throw new Error("Fret 5 was not written");
    const note = original.selected ?? reply.change.notes[0];
    if (!note) throw new Error("No note was written");
    void editor.perform(digit(7));
    const replacement = outsideEdit === "replace";
    let latest = reply.revision;
    if (outsideEdit !== "none") {
      const outside = await rust.submit(
        {
          session: score.session,
          expected: reply.revision,
          operation: "abcd".repeat(8),
          action: {
            do: "edit",
            edits: replacement
              ? [
                  { do: "deleteNote", note },
                  { do: "insertFret", at, value: quarter, stop },
                ]
              : [{ do: "changeFret", note, stop }],
          },
        },
        { first: 1, count: 8, staff, voice, step: quarter, caret: { measure, onset } },
      );
      if (outside.reply.result !== "done") throw new Error("Fret 9 was not written");
      latest = outside.reply.revision;
    }
    if (anchor) {
      void editor.perform({
        do: "click",
        click: {
          score,
          staff,
          measure,
          onset: "1",
          view: "tab",
          inside: null,
          string: 1,
          place: null,
          note: null,
        },
      });
      void editor.perform(digit(6));
    }
    releaseRetry.resolve();
    await editor.idle();
    if (dismiss) {
      expect(state(editor)).toMatchObject({ problem: { kind: "lost" }, waiting: 1 });
      loseRetries = false;
      await perform(editor, cancel);
    }

    const revision = BigInt(latest) + (anchor || !replacement ? 1n : 0n);
    expect(state(editor).page.score.revision).toBe(revision.toString());
    const first = ["0", [{ string: 1, fret: replacement ? 9 : 7 }]];
    expect(sounding(editor)).toEqual(anchor ? [first, ["1", [{ string: 1, fret: 6 }]]] : [first]);
    if (!replacement) {
      expect(selectedNote(state(editor))?.note).toBe(note);
    } else if (!anchor) {
      await perform(editor, digit(8));
      expect(sounding(editor)).toEqual([["0", [{ string: 1, fret: 8 }]]]);
    }
  },
);

test("cancelling an undelivered edit never makes a waiting Undo undo somebody else's edit", async () => {
  let dropped = false;
  const editor = new Editor({
    ...rust,
    submit: (intent, page) => {
      if (dropped) return Promise.reject(new Error("the request never left"));
      return rust.submit(intent, page);
    },
  });
  await editor.open("guitar");
  await perform(editor, digit(5), right);
  dropped = true;
  await perform(editor, digit(7), undo);
  expect(state(editor)).toMatchObject({ problem: { kind: "lost" }, waiting: 1 });
  const {
    page: { staff, score },
  } = state(editor);
  const measure = currentStop(state(editor)).measure;
  const value = { base: "quarter", dots: 0, tuplet: null } as const;
  const outside = await rust.submit(
    {
      session: score.session,
      expected: "1",
      operation: "a".repeat(32),
      action: {
        do: "edit",
        edits: [
          {
            do: "insertFret",
            at: { staff, voice: 1, measure, onset: "2" },
            value,
            stop: { string: 3, fret: 9 },
          },
        ],
      },
    },
    { first: 1, count: 8, step: value, staff, voice: 1, caret: null },
  );
  expect(outside.reply.result).toBe("done");
  dropped = false;
  await perform(editor, cancel);
  expect(sounding(editor)).toEqual([
    ["0", [{ string: 1, fret: 5 }]],
    ["2", [{ string: 3, fret: 9 }]],
  ]);
  expect(state(editor).page.score.revision).toBe("2");
});

test("a fresh Undo works even when it is typed while the canceled edit is being refreshed", async () => {
  const refreshing = defer<void>();
  const resumeRefresh = defer<void>();
  let dropped = false;
  const editor = new Editor({
    ...rust,
    submit: (intent, page) => (dropped ? Promise.reject(new Error("request dropped")) : rust.submit(intent, page)),
    read: async (session, page) => {
      refreshing.resolve();
      await resumeRefresh.promise;
      return rust.read(session, page);
    },
  });
  await editor.open("guitar");
  await perform(editor, digit(5), right);
  dropped = true;
  await perform(editor, digit(7), undo);
  expect(state(editor)).toMatchObject({ problem: { kind: "lost" }, waiting: 1 });

  dropped = false;
  const canceled = editor.perform(cancel);
  await refreshing.promise;
  const deliberateUndo = editor.perform(undo);
  resumeRefresh.resolve();
  await Promise.all([canceled, deliberateUndo]);
  expect(sounding(editor)).toEqual([]);
  expect(state(editor).page).toMatchObject({ score: { revision: "2" }, canRedo: true });
});

test("a valid anchored click after one on a deleted note still receives its keys", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  await perform(editor, digit(5), right, digit(6), { do: "time", by: -1 });
  const {
    page: { score, staff },
    selected,
  } = state(editor);
  const measure = currentStop(state(editor)).measure;
  const bar = score.parts[0]?.staves[0]?.bars[0];
  const cell = bar?.voices[0]?.cells.find((cell) => cell.onset === "1");
  if (cell?.kind !== "notes") throw new Error("Missing music");
  const other = cell.notes[0]?.note;
  const click = { score, view: "tab", staff, measure, inside: null, string: null, place: null } as const;
  await perform(
    editor,
    { do: "delete" },
    { do: "click", click: { ...click, onset: "0", note: selected } },
    { do: "click", click: { ...click, onset: "1", note: other ?? null } },
    digit(7),
  );
  expect(sounding(editor)).toEqual([["1", [{ string: 1, fret: 7 }]]]);
  expect(state(editor).selected).toBe(other);
});

test("cancelling a chord tone's fingering choice preserves the tone selected for editing", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  await perform(editor, digit(0), { do: "line", by: -1 }, digit(0), { do: "line", by: 1 }, pitchView);
  const original = state(editor).selected;
  expect(sounding(editor)).toEqual([
    [
      "0",
      [
        { string: 1, fret: 0 },
        { string: 2, fret: 0 },
      ],
    ],
  ]);
  await perform(editor, pitchC);
  expect(state(editor)).toMatchObject({ problem: { kind: "choose" }, selected: original });
  await perform(editor, cancel);
  expect(state(editor).selected).toBe(original);
  expect(state(editor).page.score.revision).toBe("2");
  await perform(editor, digit(5));
  expect(sounding(editor)).toEqual([
    [
      "0",
      [
        { string: 1, fret: 5 },
        { string: 2, fret: 0 },
      ],
    ],
  ]);
});

test.each(["an older revision", "another session"])(
  "a movement reply from %s cannot route the next fret",
  async (kind) => {
    const stalePage = defer<Awaited<ReturnType<RustPort["read"]>>>();
    const editor = new Editor({ ...rust, read: () => stalePage.promise });
    await editor.open("longGuitar");
    const { staff, score } = state(editor).page;
    const step = { base: "quarter", dots: 0, tuplet: null } as const;
    stalePage.resolve(
      await rust.read(score.session, {
        first: 192,
        count: 16,
        step,
        staff,
        voice: 1,
        caret: { number: 200, onset: "first" },
      }),
    );
    if (kind === "an older revision") await perform(editor, digit(5));
    else await editor.open("longGuitar");
    const before = sounding(editor);
    const accepted = state(editor).page.score;
    await perform(editor, { do: "goto", bar: 200 }, digit(7));
    expect(state(editor).page.score).toBe(accepted);
    expect(currentStop(state(editor)).number).toBe(1);
    expect(sounding(editor)).toEqual(before);
  },
);
