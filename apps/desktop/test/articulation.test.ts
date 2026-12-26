import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  currentCell,
  currentStop,
  Editor,
  selectedNote,
  type TechniqueKind,
  techniqueEdit,
} from "../src/editor/editor.ts";
import { describe } from "../src/editor/words.ts";
import type { Intent } from "../src/session/protocol.ts";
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

async function chord(editor: Editor) {
  await editor.open("guitarDuo");
  for (let string = 1; string < 6; string += 1) await editor.perform({ do: "line", by: -1 });
  await editor.perform({ do: "digit", digit: 0 });
  const active = state(editor);
  const cell = currentCell(active);
  const low = selectedNote(active);
  if (cell.kind !== "notes" || !low) throw new Error("Missing selected chord tone.");
  expect(cell.notes.map(({ stop }) => stop)).toEqual([
    { string: 1, fret: 0 },
    { string: 6, fret: 0 },
  ]);
  expect(low.stop?.string).toBe(6);
  return { active, cell, low };
}

test("Dead note marks only the selected low E on the first guitar", async () => {
  const editor = new Editor(rust);
  const { active, cell, low } = await chord(editor);
  const gesture = techniqueEdit(active, "dead");
  expect(gesture).toEqual({ do: "setArticulation", note: low.note, articulation: "dead", enabled: true });
  if (!gesture) throw new Error("Missing Dead note gesture.");
  await editor.perform(gesture, active.page.score, () => true);
  expect(currentCell(state(editor))).toEqual({ ...cell, notes: [cell.notes[0], { ...low, articulation: "dead" }] });
});

function onTone(editor: Editor, kind: TechniqueKind) {
  const active = state(editor);
  const gesture = techniqueEdit(active, kind);
  if (!gesture) throw new Error(`Missing ${kind} gesture.`);
  return editor.perform(gesture, active.page.score, () => true);
}

test.each(["dead", "staccato", "accent", "heavyAccent", "tenuto"] as const)(
  "%s is a reversible typed edit and affects only its own tone",
  async (kind) => {
    const submit = vi.fn(rust.submit);
    const editor = new Editor({ ...rust, submit });
    const { cell, low } = await chord(editor);
    submit.mockClear();

    await onTone(editor, kind);
    expect(currentCell(state(editor))).toEqual({ ...cell, notes: [cell.notes[0], { ...low, articulation: kind }] });
    for (const other of ["setLetRing", "setPalmMute", "dead", "staccato", "accent", "heavyAccent", "tenuto"] as const) {
      if (other !== kind) expect(techniqueEdit(state(editor), other)).toBeNull();
    }
    const active = state(editor);
    await editor.perform(
      { do: "setArticulation", note: low.note, articulation: kind, enabled: true },
      active.page.score,
      () => true,
    );
    await editor.perform(
      { do: "setArticulation", note: low.note, articulation: kind === "dead" ? "tenuto" : "dead", enabled: false },
      active.page.score,
      () => true,
    );
    const upper = cell.notes[0];
    if (!upper) throw new Error("Missing upper chord tone.");
    await editor.perform(
      { do: "setArticulation", note: upper.note, articulation: kind, enabled: false },
      active.page.score,
      () => true,
    );

    await onTone(editor, kind);
    expect(currentCell(state(editor))).toEqual(cell);
    expect(submit.mock.calls.map(([{ action }]) => action)).toEqual(
      [true, false].map((enabled) => ({
        do: "edit",
        edits: [{ do: "setArticulation", articulation: kind, note: low.note, enabled }],
      })),
    );
  },
);

test("linked chord tones keep independent marks, and a dead stroke keeps its fingering through history", async () => {
  const editor = new Editor(rust);
  const { active, cell, low } = await chord(editor);
  const upper = cell.notes[0];
  if (!upper) throw new Error("Missing upper chord tone.");
  await onTone(editor, "dead");
  expect(describe(state(editor))).toContain("unpitched stroke, string 6 fret 0");
  expect(describe(state(editor))).not.toContain("sounds");

  const { measure, onset } = currentStop(active);
  const pick = (note: string) => {
    const { page } = state(editor);
    return editor.perform({
      do: "click",
      click: {
        score: page.score,
        staff: page.staff,
        view: "staff",
        measure,
        onset,
        note,
        inside: null,
        string: null,
        place: null,
      },
    });
  };
  await pick(upper.note);
  await onTone(editor, "heavyAccent");
  expect(currentCell(state(editor))).toEqual({
    ...cell,
    notes: [
      { ...upper, articulation: "heavyAccent" },
      { ...low, articulation: "dead" },
    ],
  });

  await pick(low.note);
  await editor.perform({ do: "view", view: "tab" });
  await editor.perform({ do: "digit", digit: 4 });
  const refretted = selectedNote(state(editor));
  expect(refretted).toMatchObject({ note: low.note, midi: 44, stop: { string: 6, fret: 4 }, articulation: "dead" });

  await onTone(editor, "dead");
  const clear = selectedNote(state(editor));
  expect(clear).toEqual({ ...refretted, articulation: undefined });
  expect(describe(state(editor))).toContain("sounds G♯2, string 6 fret 4");
  await editor.perform({ do: "undo" });
  expect(selectedNote(state(editor))).toEqual(refretted);
  await editor.perform({ do: "redo" });
  expect(selectedNote(state(editor))).toEqual(clear);
  await onTone(editor, "tenuto");
  expect(currentCell(state(editor))).toMatchObject({
    notes: [
      { note: upper.note, articulation: "heavyAccent" },
      { note: low.note, articulation: "tenuto" },
    ],
  });
});

test("legacy marks block a new articulation until the selected tone is cleared", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  const { low } = await chord(editor);
  for (const legacy of ["setLetRing", "setPalmMute"] as const) {
    await onTone(editor, legacy);
    const active = state(editor);
    expect(techniqueEdit(active, "accent")).toBeNull();
    submit.mockClear();
    await editor.perform(
      { do: "setArticulation", note: low.note, articulation: "accent", enabled: true },
      active.page.score,
      () => true,
    );
    expect(submit).not.toHaveBeenCalled();
    await onTone(editor, legacy);
    expect(techniqueEdit(state(editor), "accent")).toMatchObject({ articulation: "accent", enabled: true });
  }
});

test("retiring the drawing at either gate or queuing a digit blocks the articulation write", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  const { active, low } = await chord(editor);
  const request = { do: "setArticulation", note: low.note, articulation: "tenuto", enabled: true } as const;
  submit.mockClear();
  await editor.perform(request, active.page.score);
  await editor.perform(request, active.page.score, () => false);
  let installed = true;
  const pending = editor.perform(request, active.page.score, () => installed);
  installed = false;
  await pending;
  expect(submit).not.toHaveBeenCalled();

  const digit = editor.perform({ do: "digit", digit: 1 });
  await editor.perform(request, active.page.score, () => true);
  await digit;
  expect(techniqueEdit(state(editor), "tenuto")).toBeNull();
  expect(state(editor).typed).toBe("1");
  expect(submit).not.toHaveBeenCalled();
  await editor.perform({ do: "cancel" });
  await onTone(editor, "tenuto");
  expect(submit).toHaveBeenCalledTimes(1);
});

test("a lost acknowledgement retries the same articulation, target and desired state as one Undo step", async () => {
  const attempts: Intent[] = [];
  const editor = new Editor({
    ...rust,
    submit: async (intent, page) => {
      const result = await rust.submit(intent, page);
      if (intent.action.do === "edit" && intent.action.edits[0]?.do === "setArticulation") {
        attempts.push(intent);
        if (attempts.length === 1) throw new Error("Lost marked-tone acknowledgement.");
      }
      return result;
    },
  });
  const { cell, low } = await chord(editor);
  await Promise.all([onTone(editor, "accent"), onTone(editor, "tenuto")]);
  expect(attempts).toHaveLength(2);
  expect(attempts[1]).toEqual(attempts[0]);
  expect(selectedNote(state(editor))).toEqual({ ...low, articulation: "accent" });
  await editor.perform({ do: "undo" });
  expect(currentCell(state(editor))).toEqual(cell);
});

test("a stale mark is named in the refusal and never replays over the updated stop", async () => {
  let attempts = 0;
  const editor = new Editor({
    ...rust,
    submit: async (intent, page) => {
      const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
      if (edit?.do === "setArticulation" && ++attempts === 1) {
        const competing = await rust.submit(
          {
            ...intent,
            operation: "00000000000000000000000000000001",
            action: { do: "edit", edits: [{ do: "changeFret", note: edit.note, stop: { string: 6, fret: 5 } }] },
          },
          page,
        );
        expect(competing.reply.result).toBe("done");
      }
      return rust.submit(intent, page);
    },
  });
  const { low } = await chord(editor);
  await onTone(editor, "heavyAccent");
  expect(state(editor).problem).toMatchObject({
    kind: "refused",
    message: expect.stringContaining("try Heavy accent again"),
  });
  await editor.perform({ do: "confirm" });
  expect(attempts).toBe(1);
  expect(selectedNote(state(editor))).toMatchObject({ note: low.note, stop: { string: 6, fret: 5 } });
  expect(selectedNote(state(editor))?.articulation).toBeUndefined();
  await onTone(editor, "heavyAccent");
  expect(attempts).toBe(2);
  expect(selectedNote(state(editor))?.articulation).toBe("heavyAccent");
});
