import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { currentCell, currentStop, currentValue, Editor, type Gesture } from "../src/editor/editor.ts";
import { describe } from "../src/editor/words.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

function state(editor: Editor) {
  const active = editor.state();
  if (!active) throw new Error("Missing the open score.");
  return active;
}

test("queued rhythm and fret gestures use one exact input step and toggle each factor independently", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  const entry: Gesture[] = [
    { do: "base", base: "eighth" },
    { do: "dot", dots: 2 },
    { do: "triplet" },
    { do: "digit", digit: 1 },
    { do: "digit", digit: 2 },
    { do: "time", by: 1 },
  ];
  for (const gesture of entry) void editor.perform(gesture);
  await editor.idle();
  const triplet = { actual: 3, normal: 2 };
  const value = { base: "eighth", dots: 2, tuplet: triplet };
  expect(state(editor).step).toEqual(value);
  expect(currentStop(state(editor)).onset).toBe("7/12");
  expect(submit).toHaveBeenCalledTimes(1);
  expect(submit.mock.calls[0]?.[0].action).toMatchObject({
    do: "edit",
    edits: [{ do: "insertFret", at: { onset: "0" }, value, stop: { string: 1, fret: 12 } }],
  });
  await editor.perform({ do: "time", by: -1 });
  const original = currentCell(state(editor));
  if (original.kind !== "notes") throw new Error("Missing the new note.");
  expect(describe(state(editor))).toContain("double-dotted eighth triplet");

  const edits = [
    { gesture: { do: "triplet" }, dots: 2, ratio: null },
    { gesture: { do: "triplet" }, dots: 2, ratio: triplet },
    { gesture: { do: "dot" }, dots: 1, ratio: triplet },
    { gesture: { do: "dot" }, dots: 0, ratio: triplet },
    { gesture: { do: "dot", dots: 2 }, dots: 2, ratio: triplet },
    { gesture: { do: "dot", dots: 2 }, dots: 0, ratio: triplet },
  ] as const;
  for (const [index, { gesture, dots, ratio }] of edits.entries()) {
    await editor.perform(gesture);
    const changed = { ...value, dots, tuplet: ratio };
    expect(currentCell(state(editor))).toEqual({ ...original, value: changed });
    expect(state(editor).step).toEqual(changed);
    expect(submit).toHaveBeenCalledTimes(index + 2);
    expect(submit.mock.lastCall?.[0].action).toEqual({
      do: "edit",
      edits: [{ do: "changeDuration", event: original.event, value: changed }],
    });
  }
});

test("the Triplet gesture preserves another written ratio and the caret's exact onset", async () => {
  const submit = vi.fn(rust.submit);
  const fifth = { base: "eighth", dots: 0, tuplet: { actual: 5, normal: 4 } } as const;
  const editor = new Editor({
    ...rust,
    submit,
    open: async (choice, request) => {
      const page = await rust.open(choice, request);
      const measure = page.score.measures[0]?.measure;
      if (!measure) throw new Error("Missing the first measure.");
      const onset = "1/5";
      const intent = {
        session: page.score.session,
        expected: page.score.revision,
        operation: `${"0".repeat(31)}1`,
        action: {
          do: "edit",
          edits: [
            {
              do: "insertFret",
              at: { staff: page.staff, voice: page.voice, measure, onset },
              value: fifth,
              stop: { string: 1, fret: 3 },
            },
          ],
        },
      } as const;
      const inserted = await rust.submit(intent, { ...request, caret: { measure, onset } });
      if (inserted.reply.result !== "done") throw new Error("Could not seed the original quintuplet exercise.");
      return inserted.page;
    },
  });
  await editor.open("guitar");
  const original = currentCell(state(editor));
  expect(original).toMatchObject({ kind: "notes", onset: "1/5", value: fifth });
  expect(describe(state(editor))).toContain("eighth 5:4 tuplet");
  await editor.perform({ do: "triplet" });
  expect(submit).not.toHaveBeenCalled();
  expect(currentCell(state(editor))).toEqual(original);

  await editor.perform({ do: "dot", dots: 2 });
  await editor.perform({ do: "length", by: -1 });
  expect(currentCell(state(editor))).toEqual({ ...original, value: { ...fifth, base: "sixteenth", dots: 2 } });
  expect(currentStop(state(editor)).onset).toBe("1/5");
  await editor.perform({ do: "base", base: "eighth" });
  expect(currentValue(state(editor))).toEqual({ base: "eighth", dots: 0, tuplet: null });
  expect(currentStop(state(editor)).onset).toBe("1/5");
});

test("Rust refuses a longer duration at the bar line without changing the note or input grid", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  await editor.perform({ do: "edge", to: "last" });
  await editor.perform({ do: "base", base: "eighth" });
  await editor.perform({ do: "digit", digit: 3 });
  const before = state(editor);
  expect(currentStop(before).onset).toBe("3");
  await editor.perform({ do: "base", base: "half" });
  const after = state(editor);
  expect(submit.mock.lastCall?.[0].action).toMatchObject({ do: "edit", edits: [{ do: "changeDuration" }] });
  expect(after.problem).toMatchObject({
    kind: "refused",
    message: "This does not fit: the bar ends before the note does.",
  });
  expect(after.step).toEqual(before.step);
  expect(after.page.score).toEqual(before.page.score);
  expect(currentCell(after)).toEqual(currentCell(before));
  expect(currentStop(after)).toEqual(currentStop(before));
});
