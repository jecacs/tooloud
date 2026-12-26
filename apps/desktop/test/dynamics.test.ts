import type { DynamicMark } from "@too-loud/notation-adapter";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { barDynamicReadout } from "../src/editor/dynamics.ts";
import {
  currentBar,
  currentCell,
  currentStop,
  dynamicGesture,
  Editor,
  removeBarDynamic,
  selectedNote,
} from "../src/editor/editor.ts";
import type { Intent } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

function state(editor: Editor) {
  const value = editor.state();
  if (!value) throw new Error("Missing open score.");
  return value;
}

function request(editor: Editor, level: Parameters<typeof dynamicGesture>[1]) {
  const active = state(editor);
  const gesture = dynamicGesture(active, level);
  if (!gesture) throw new Error("Missing dynamic gesture.");
  return { active, gesture };
}

function write(editor: Editor, level: Parameters<typeof dynamicGesture>[1]) {
  const { active, gesture } = request(editor, level);
  return editor.perform(gesture, active.page.score, () => true);
}

function marks(editor: Editor) {
  return currentBar(state(editor)).dynamics;
}

test("all eight dynamic edits keep chord tones, their techniques and the other guitar", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitarDuo");
  for (let string = 1; string < 6; string += 1) await editor.perform({ do: "line", by: -1 });
  await editor.perform({ do: "digit", digit: 0 });
  const markedTone = selectedNote(state(editor));
  if (!markedTone) throw new Error("Missing low chord tone.");
  await editor.perform(
    { do: "setArticulation", articulation: "accent", note: markedTone.note, enabled: true },
    state(editor).page.score,
    () => true,
  );
  const initial = state(editor);
  const chord = currentCell(initial);
  expect(chord).toMatchObject({
    kind: "notes",
    notes: [{ stop: { string: 1, fret: 0 } }, { stop: { string: 6, fret: 0 }, articulation: "accent" }],
  });
  const { staff } = initial.page;
  const { measure } = currentStop(initial);
  const levels = ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff"] as const;
  submit.mockClear();
  for (const level of levels) {
    await write(editor, level);
    expect(marks(editor)).toEqual([{ onset: "0", voice: null, level }]);
    expect(currentCell(state(editor))).toEqual(chord);
    expect(state(editor).selected).toBe(markedTone.note);
    expect(state(editor).page.score.parts[1]).toEqual(initial.page.score.parts[1]);
  }
  await write(editor, "fff");
  expect(marks(editor)).toBeUndefined();
  expect(submit.mock.calls.map(([{ action }]) => action)).toEqual(
    [
      ...levels.map((level) => ({ do: "setDynamic", staff, measure, onset: "0", level })),
      { do: "removeDynamic", staff, measure, onset: "0" },
    ].map((edit) => ({ do: "edit", edits: [edit] })),
  );
  await editor.perform({ do: "undo" });
  expect(marks(editor)).toEqual([{ onset: "0", voice: null, level: "fff" }]);
  await editor.perform({ do: "undo" });
  expect(marks(editor)).toEqual([{ onset: "0", voice: null, level: "ff" }]);
  await editor.perform({ do: "redo" });
  expect(marks(editor)).toEqual([{ onset: "0", voice: null, level: "fff" }]);
  expect(currentCell(state(editor))).toEqual(chord);
  expect(state(editor).selected).toBe(markedTone.note);
});

test("empty time, retired ink, pending digits, a range and changed ink in the queue send no writes", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  expect(dynamicGesture(state(editor), "ppp")).toBeNull();
  await editor.perform({ do: "digit", digit: 0 });
  const { active, gesture } = request(editor, "ppp");
  submit.mockClear();
  await editor.perform(gesture, active.page.score);
  await editor.perform(gesture, active.page.score, () => false);
  let live = true;
  const queued = editor.perform(gesture, active.page.score, () => live);
  live = false;
  await queued;
  expect(submit).not.toHaveBeenCalled();

  const digit = editor.perform({ do: "digit", digit: 1 });
  await editor.perform(gesture, active.page.score, () => true);
  await digit;
  expect(state(editor).typed).toBe("1");
  await editor.perform(gesture, state(editor).page.score, () => true);
  expect(dynamicGesture(state(editor), "ppp")).toBeNull();
  await editor.perform({ do: "cancel" });
  await editor.perform({ do: "selectAllBars" });
  expect(dynamicGesture(state(editor), "ppp")).toBeNull();
  await editor.perform(gesture, state(editor).page.score, () => true);
  expect(submit).not.toHaveBeenCalled();
  expect(marks(editor)).toBeUndefined();
});

test("a stale reply waits for a new palette action and a lost acknowledgement keeps its operation", async () => {
  const attempts: Intent[] = [];
  let release = () => {};
  let entered = () => {};
  const enteredWrite = new Promise<void>((resolve) => {
    entered = resolve;
  });
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  const editor = new Editor({
    ...rust,
    submit: async (intent, page) => {
      const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
      if (edit?.do !== "setDynamic") return rust.submit(intent, page);
      attempts.push(intent);
      if (attempts.length === 1) {
        const note = selectedNote(state(editor));
        if (!note) throw new Error("Missing the active target.");
        expect(
          (
            await rust.submit(
              {
                ...intent,
                operation: "00000000000000000000000000000001",
                action: { do: "edit", edits: [{ do: "changeFret", note: note.note, stop: { string: 1, fret: 5 } }] },
              },
              page,
            )
          ).reply.result,
        ).toBe("done");
        entered();
        await wait;
      }
      const result = await rust.submit(intent, page);
      if (attempts.length === 2) throw new Error("Lost acknowledgement.");
      return result;
    },
  });
  await editor.open("guitarDuo");
  const original = selectedNote(state(editor));
  const pending = write(editor, "ppp");
  await enteredWrite;
  const queuedConfirmation = editor.perform({ do: "confirm" });
  release();
  await Promise.all([pending, queuedConfirmation]);
  expect(attempts).toHaveLength(1);
  expect(marks(editor)).toBeUndefined();
  expect(selectedNote(state(editor))).toMatchObject({ note: original?.note, stop: { string: 1, fret: 5 } });
  await editor.perform({ do: "confirm" });
  expect(attempts).toHaveLength(1);

  await write(editor, "fff");
  expect(attempts).toHaveLength(3);
  expect(attempts[2]).toBe(attempts[1]);
  expect(attempts[1]?.expected).not.toBe(attempts[0]?.expected);
  expect(marks(editor)).toEqual([{ onset: "0", voice: null, level: "fff" }]);
  await editor.perform({ do: "undo" });
  expect(marks(editor)).toBeUndefined();
  expect(selectedNote(state(editor))).toMatchObject({ note: original?.note, stop: { string: 1, fret: 5 } });
});

test("a written staff mark remains removable when its event has gone, and voice scope keeps its own marks", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  await write(editor, "mp");
  await editor.perform({ do: "delete" });
  const active = state(editor);
  expect(currentCell(active).kind).toBe("space");
  expect(dynamicGesture(active, "mf")).toBeNull();
  const bar = currentBar(active);
  const [orphan] = barDynamicReadout(bar);
  if (!orphan) throw new Error("Missing the staff mark in empty time.");
  expect(orphan).toEqual({ level: "mp", onset: "0", voice: null });
  const scoped = { ...orphan, voice: 1, level: "p" } as const;
  const barWithOverride = { ...bar, dynamics: [orphan, scoped] };
  expect(barDynamicReadout(barWithOverride)).toEqual([orphan, scoped]);
  expect(removeBarDynamic(active, scoped)).toBeNull();
  const remove = removeBarDynamic(active, orphan);
  if (!remove) throw new Error("Missing the removal for the orphaned mark.");
  await editor.perform(remove, active.page.score, () => true);
  expect(marks(editor)).toBeUndefined();
  await editor.perform({ do: "undo" });
  expect(marks(editor)).toEqual([orphan]);
  expect(currentCell(state(editor)).kind).toBe("space");
});

test("a pitched chord on the current piano staff keeps its selected tone and the other staff", async () => {
  const editor = new Editor(rust);
  await editor.open("piano");
  await editor.perform({ do: "goto", bar: 2 });
  const active = state(editor);
  const chord = currentCell(active);
  expect(chord).toMatchObject({ kind: "notes", notes: [{ stop: null }, { stop: null }] });
  expect(active.selected).not.toBeNull();
  const other = active.page.score.parts[0]?.staves[1];
  await write(editor, "mf");
  expect(marks(editor)).toEqual([{ level: "mf", voice: null, onset: "0" }]);
  expect(state(editor).selected).toBe(active.selected);
  expect(currentCell(state(editor))).toEqual(chord);
  expect(state(editor).page.score.parts[0]?.staves[1]).toEqual(other);
  await editor.perform({ do: "undo" });
  expect(marks(editor)).toBeUndefined();
  expect(state(editor).selected).toBe(active.selected);
});

test("a full bar of off-attack dynamics has one bounded lookup per immutable projection", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  const original = state(editor);
  const ownBar = currentBar(original);
  const markCount = 16_384;
  let onsetReads = 0;
  let cellReads = 0;
  const dynamics = Array.from({ length: markCount }, (_, index): DynamicMark => {
    let numerator = index;
    let denominator = 4_096;
    while (denominator > 1 && numerator % 2 === 0) {
      numerator /= 2;
      denominator /= 2;
    }
    const onset = denominator === 1 ? String(numerator) : `${numerator}/${denominator}`;
    return {
      get onset() {
        onsetReads += 1;
        return onset;
      },
      voice: null,
      level: "ppp",
    };
  });
  const marked = {
    ...ownBar,
    dynamics,
    voices: ownBar.voices.map(({ voice, cells }) => ({
      voice,
      get cells() {
        cellReads += 1;
        return cells;
      },
    })),
  };
  const page = {
    ...original.page,
    score: {
      ...original.page.score,
      parts: original.page.score.parts.map((part) => ({
        ...part,
        staves: part.staves.map((staff) => ({
          ...staff,
          bars: staff.bars.map((bar) => (bar === ownBar ? marked : bar)),
        })),
      })),
    },
  };
  const active = { ...original, page };
  const list = barDynamicReadout(currentBar(active));
  expect(list).toHaveLength(markCount);
  expect(list.at(-1)).toBe(dynamics.at(-1));
  expect(onsetReads).toBeLessThanOrEqual(markCount * 3);
  expect(cellReads).toBeLessThanOrEqual(marked.voices.length);
  const indexedReads = onsetReads;

  expect(barDynamicReadout(currentBar(active))).toBe(list);
  for (const mark of list.slice(-8)) {
    expect(removeBarDynamic(active, mark)?.edit).toMatchObject({ do: "removeDynamic", onset: mark.onset });
  }
  expect(onsetReads - indexedReads).toBeLessThanOrEqual(32);
  expect(cellReads).toBeLessThanOrEqual(marked.voices.length);
});
