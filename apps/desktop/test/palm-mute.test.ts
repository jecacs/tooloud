import { randomUUID } from "node:crypto";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  currentCell,
  currentStop,
  Editor,
  type EditorState,
  selectedNote,
  type TechniqueKind,
  techniqueEdit,
} from "../src/editor/editor.ts";
import type { Edit } from "../src/session/protocol.ts";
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

function tones(editor: Editor) {
  const cell = currentCell(state(editor));
  if (cell.kind !== "notes") throw new Error("Missing chord.");
  return cell.notes;
}

test("Palm mute marks only the selected low E on the first guitar", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  for (let string = 1; string < 6; string += 1) await editor.perform({ do: "line", by: -1 });
  await editor.perform({ do: "digit", digit: 0 });
  const before = tones(editor);
  expect(before.map(({ stop }) => stop)).toEqual([
    { string: 1, fret: 0 },
    { string: 6, fret: 0 },
  ]);
  const low = selectedNote(state(editor));
  if (!low) throw new Error("Missing low E.");
  expect(low.stop?.string).toBe(6);

  const gesture = techniqueEdit(state(editor), "setPalmMute");
  expect(gesture).toEqual({ do: "setPalmMute", note: low.note, enabled: true });
  if (!gesture) throw new Error("Missing Palm mute action.");
  await editor.perform(gesture, state(editor).page.score, () => true);
  expect(tones(editor)).toEqual([before[0], { ...low, palmMute: true }]);
});

function submitDirect(active: EditorState, edit: Edit) {
  const { session, revision } = active.page.score;
  const { measure, onset } = currentStop(active);
  return rust.submit(
    { session, expected: revision, operation: randomUUID().replaceAll("-", ""), action: { do: "edit", edits: [edit] } },
    {
      first: 1,
      count: 16,
      step: active.step,
      staff: active.page.staff,
      voice: active.page.voice,
      caret: { measure, onset },
    },
  );
}

async function toggle(editor: Editor, kind: TechniqueKind) {
  const active = state(editor);
  const gesture = techniqueEdit(active, kind);
  if (!gesture) throw new Error(`Missing ${kind}.`);
  await editor.perform(gesture, active.page.score, () => true);
}

test("an empty position and a pitched tone cannot admit Palm mute", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  expect(techniqueEdit(state(editor), "setPalmMute")).toBeNull();
  await editor.open("piano");
  await editor.perform({ do: "confirm" });
  const active = state(editor);
  const selected = selectedNote(active);
  if (!selected) throw new Error("Missing piano tone.");
  expect(selected.stop).toBeNull();
  expect(techniqueEdit(active, "setPalmMute")).toBeNull();
  const gesture = { do: "setPalmMute", note: selected.note, enabled: true } as const;
  submit.mockClear();
  await editor.perform(gesture, active.page.score, () => true);
  expect(submit).not.toHaveBeenCalled();
  expect(state(editor)).toBe(active);
  const result = await submitDirect(active, gesture);
  expect(result.reply).toMatchObject({ result: "refused", refusal: { reason: "wrongInstrument" } });
  expect(result.page.score).toEqual(active.page.score);
});

test.each([
  ["setLetRing", "setPalmMute"],
  ["setPalmMute", "setLetRing"],
] as const)("%s must be cleared on the selected tone before %s can be applied", async (mark, opposite) => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitarDuo");
  await toggle(editor, mark);
  const marked = state(editor);
  const [note] = tones(editor);
  if (!note) throw new Error("Missing marked tone.");
  const request = { do: opposite, note: note.note, enabled: true } as const;
  expect(techniqueEdit(marked, mark)).toEqual({ do: mark, note: note.note, enabled: false });
  expect(techniqueEdit(marked, opposite)).toBeNull();
  submit.mockClear();
  await editor.perform(request, marked.page.score, () => true);
  await editor.perform({ do: mark, note: note.note, enabled: true }, marked.page.score, () => true);
  expect(submit).not.toHaveBeenCalled();
  const refusal = await submitDirect(marked, request);
  expect(refusal.reply).toMatchObject({ result: "refused", refusal: { reason: "conflictingFrettedMarks" } });
  expect(refusal.page.score).toEqual(marked.page.score);

  await toggle(editor, mark);
  expect(tones(editor)[0]?.palmMute).toBeUndefined();
  expect(tones(editor)[0]?.letRing).toBeUndefined();
  await toggle(editor, opposite);
  expect(tones(editor)[0]).toMatchObject({
    note: note.note,
    [opposite === "setPalmMute" ? "palmMute" : "letRing"]: true,
  });
  expect(submit.mock.calls.map(([{ action }]) => action)).toEqual([
    { do: "edit", edits: [{ do: mark, note: note.note, enabled: false }] },
    { do: "edit", edits: [request] },
  ]);
});

test("adjacent equal pitches on different strings keep separate marks through linked selections", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  const first = currentStop(state(editor));
  const open = selectedNote(state(editor));
  if (!open) throw new Error("Missing open E.");
  expect(open).not.toHaveProperty("tieCandidate");
  expect(open).not.toHaveProperty("tieMusicXmlOutgoingLimited");
  await editor.perform({ do: "time", by: 1 });
  await editor.perform({ do: "line", by: -1 });
  await editor.perform({ do: "digit", digit: 5 });
  const fretted = selectedNote(state(editor));
  if (!fretted) throw new Error("Missing fretted E.");
  expect(open).toMatchObject({ midi: 64, stop: { string: 1, fret: 0 } });
  expect(fretted).toMatchObject({ midi: 64, stop: { string: 2, fret: 5 } });
  expect(fretted.note).not.toBe(open.note);
  await toggle(editor, "setPalmMute");

  const active = state(editor);
  await editor.perform({
    do: "click",
    click: {
      score: active.page.score,
      view: "staff",
      staff: active.page.staff,
      measure: first.measure,
      onset: first.onset,
      inside: null,
      string: null,
      place: null,
      note: open.note,
    },
  });
  const source = { ...open, tieCandidate: fretted.note, tieMusicXmlOutgoingLimited: true };
  expect(selectedNote(state(editor))).toEqual(source);
  await toggle(editor, "setLetRing");
  expect(selectedNote(state(editor))).toEqual({ ...source, letRing: true });
  await editor.perform({ do: "time", by: 1 });
  expect(selectedNote(state(editor))).toEqual({ ...fretted, palmMute: true });
  await editor.perform({ do: "view", view: "tab" });
  expect(selectedNote(state(editor))).toEqual({ ...fretted, palmMute: true });
});
