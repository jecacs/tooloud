import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  currentBar,
  currentStop,
  Editor,
  type EditorState,
  incomingTieGesture,
  selectedNote,
  tieGesture,
} from "../src/editor/editor.ts";
import type { Intent, PageRequest } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

function state(editor: Editor): EditorState {
  const active = editor.state();
  if (!active) throw new Error("Missing open score.");
  return active;
}

async function makeQuarters(editor: Editor) {
  await editor.open("guitar");
  for (let index = 0; index < 3; index += 1) {
    await editor.perform({ do: "digit", digit: 0 });
    if (index < 2) await editor.perform({ do: "time", by: 1 });
  }
  await editor.perform({ do: "edge", to: "first" });
}

function quarters(editor: Editor) {
  return currentBar(state(editor)).voices[0]?.cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])) ?? [];
}

function selectTie(editor: Editor) {
  const gesture = tieGesture(state(editor));
  if (!gesture) throw new Error("Missing outgoing tie action.");
  return gesture;
}

function toggle(editor: Editor) {
  const gesture = selectTie(editor);
  return editor.perform(gesture, gesture.basis.page.score, () => true);
}

function editOf(intent: Intent) {
  if (intent.action.do !== "edit") return undefined;
  const first = intent.action.edits[0];
  return first?.do === "setTie" ? first : undefined;
}

function pageRequest(active: EditorState): PageRequest {
  const { measure, onset } = currentStop(active);
  return {
    first: 1,
    count: 16,
    step: active.step,
    staff: active.page.staff,
    voice: active.page.voice,
    caret: { measure, onset },
  };
}

test("each outgoing edge is one edit and removing the middle edge leaves its incoming edge intact", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await makeQuarters(editor);
  const initial = state(editor);
  const [first, middle, last] = quarters(editor);
  if (!first || !middle || !last) throw new Error("Missing three open quarters.");
  expect(first).toHaveProperty("tieCandidate", middle.note);
  expect(middle).toHaveProperty("tieCandidate", last.note);

  const firstEdge = { do: "setTie", from: first.note, to: middle.note, enabled: true } as const;
  const secondEdge = { do: "setTie", from: middle.note, to: last.note, enabled: true } as const;
  const invalid = { ...firstEdge, unexpected: true };
  await expect(
    rust.submit(
      {
        session: initial.page.score.session,
        expected: initial.page.score.revision,
        operation: "00000000000000000000000000000001",
        action: { do: "edit", edits: [invalid] },
      },
      pageRequest(initial),
    ),
  ).rejects.toMatchObject({ reason: "badCall" });
  submit.mockClear();

  await toggle(editor);
  expect(submit).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({ expected: initial.page.score.revision, action: { do: "edit", edits: [firstEdge] } }),
    pageRequest(initial),
  );
  expect(state(editor).selected).toBe(first.note);

  await editor.perform({ do: "time", by: 1 });
  expect(selectedNote(state(editor))).toMatchObject({
    note: middle.note,
    tieFrom: first.note,
    tieCandidate: last.note,
  });
  await toggle(editor);
  expect(state(editor).selected).toBe(middle.note);
  expect(submit.mock.lastCall?.[0].action).toEqual({ do: "edit", edits: [secondEdge] });
  const links = () => quarters(editor).map(({ note, tieFrom, tieTo }) => [note, tieFrom, tieTo]);
  const chain = [
    [first.note, undefined, middle.note],
    [middle.note, first.note, last.note],
    [last.note, middle.note, undefined],
  ];
  expect(links()).toEqual(chain);
  expect(quarters(editor).map(({ stop }) => stop)).toEqual([
    { string: 1, fret: 0 },
    { string: 1, fret: 0 },
    { string: 1, fret: 0 },
  ]);

  await toggle(editor);
  expect(state(editor).selected).toBe(middle.note);
  expect(submit.mock.lastCall?.[0].action).toEqual({ do: "edit", edits: [{ ...secondEdge, enabled: false }] });
  const incomingOnly = [
    [first.note, undefined, middle.note],
    [middle.note, first.note, undefined],
    [last.note, undefined, undefined],
  ];
  expect(links()).toEqual(incomingOnly);
  await editor.perform({ do: "undo" });
  expect(links()).toEqual(chain);
  await editor.perform({ do: "redo" });
  expect(links()).toEqual(incomingOnly);
});

test("among equal MIDI tones only the unique same-string candidate is offered to a dense chord's selected tone", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 0 });
  for (let string = 2; string <= 6; string += 1) {
    await editor.perform({ do: "line", by: -1 });
    await editor.perform({ do: "digit", digit: 0 });
  }
  for (let string = 6; string > 2; string -= 1) await editor.perform({ do: "line", by: 1 });
  await editor.perform({ do: "time", by: 1 });
  await editor.perform({ do: "digit", digit: 5 });
  await editor.perform({ do: "line", by: -1 });
  await editor.perform({ do: "digit", digit: 9 });
  await editor.perform({ do: "edge", to: "first" });
  await editor.perform({ do: "line", by: 1 });
  await editor.perform({ do: "line", by: 1 });
  expect(selectedNote(state(editor))).toMatchObject({ midi: 64, stop: { string: 1, fret: 0 } });
  expect(tieGesture(state(editor))).toBeNull();

  await editor.perform({ do: "time", by: 1 });
  await editor.perform({ do: "digit", digit: 0 });
  const destination = selectedNote(state(editor));
  if (!destination) throw new Error("Missing the added same-string unison.");
  const match = quarters(editor).filter(({ midi }) => midi === 64);
  expect(match.map(({ stop }) => stop)).toEqual([
    { string: 1, fret: 0 },
    { string: 2, fret: 5 },
    { string: 3, fret: 9 },
    { string: 1, fret: 0 },
  ]);
  await editor.perform({ do: "edge", to: "first" });
  const gesture = selectTie(editor);
  expect(gesture.edit.to).toBe(destination.note);
  await toggle(editor);
  const written = quarters(editor);
  expect(written).toHaveLength(9);
  expect(written.filter(({ tieTo }) => tieTo !== undefined).map(({ note }) => note)).toEqual([gesture.edit.from]);
  expect(written.filter(({ tieFrom }) => tieFrom !== undefined).map(({ note }) => note)).toEqual([destination.note]);
});

test("a pitched tone on the piano staff ties across the written bar without a fingering", async () => {
  const editor = new Editor(rust);
  await editor.open("piano");
  const { page } = state(editor);
  const bass = page.score.parts[0]?.staves[1];
  if (!bass) throw new Error("Missing the lower piano staff.");
  expect(await editor.selectTrack(bass.staff, page.score)).toBe(true);
  await editor.perform({ do: "edge", to: "last" });
  const source = selectedNote(state(editor));
  if (!source) throw new Error("Missing the last tone of the first bar.");
  expect(source).toMatchObject({ midi: 45, stop: null });
  const { edit } = selectTie(editor);
  await toggle(editor);
  expect(selectedNote(state(editor))).toMatchObject({ note: source.note, stop: null, tieTo: edit.to });
  await editor.perform({ do: "goto", bar: 2 });
  expect(selectedNote(state(editor))).toMatchObject({ note: edit.to, stop: null, tieFrom: source.note });
});

test("the old gesture cannot pass a changed drawing, selection, queue, range, fret draft or document", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await makeQuarters(editor);
  const original = selectTie(editor);
  const oldDrawing = original.basis.page.score;
  const visible = () => true;
  submit.mockClear();

  await editor.perform(original, oldDrawing);
  await editor.perform(original, oldDrawing, () => false);
  await editor.perform({ ...original, edit: { ...original.edit, to: original.edit.from } }, oldDrawing, visible);
  let placed = true;
  const retiring = editor.perform(original, oldDrawing, () => placed);
  placed = false;
  await retiring;

  const pending = editor.perform({ do: "digit", digit: 1 });
  await editor.perform(original, oldDrawing, visible);
  await pending;
  expect(state(editor).typed).toBe("1");
  expect(tieGesture(state(editor))).toBeNull();
  await editor.perform({ do: "cancel" });
  await editor.perform({ do: "selectAllBars" });
  expect(tieGesture(state(editor))).toBeNull();
  await editor.perform({ do: "cancel" });
  await editor.perform({ do: "time", by: 1 });
  expect(tieGesture(state(editor))).not.toBeNull();
  await editor.perform(original, state(editor).page.score, visible);
  await editor.perform({ do: "edge", to: "first" });
  await editor.perform(original, state(editor).page.score, visible);

  await editor.open("guitarDuo");
  const current = state(editor).page;
  const lower = current.score.parts[1]?.staves[0];
  if (!lower) throw new Error("Missing the second guitar.");
  const switching = editor.selectTrack(lower.staff, current.score);
  await editor.perform(original, current.score, visible);
  expect(await switching).toBe(true);
  expect(tieGesture(state(editor))).not.toBeNull();
  expect(submit).not.toHaveBeenCalled();
});

test("a tie gesture leaves an open fingering decision untouched", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await makeQuarters(editor);
  const original = selectTie(editor);
  await editor.perform({ do: "view", view: "staff" });
  await editor.perform({ do: "letter", letter: "D" });
  try {
    expect(state(editor).problem?.kind).toBe("choose");
    submit.mockClear();
    expect(tieGesture(state(editor))).toBeNull();
    await editor.perform(original, state(editor).page.score, () => true);
    expect(state(editor).problem?.kind).toBe("choose");
    expect(submit).not.toHaveBeenCalled();
  } finally {
    await editor.perform({ do: "cancel" });
  }
});

test("a stale destination is never replaced by a retry and a lost acknowledgment reuses the operation", async () => {
  const attempts: Intent[] = [];
  const editor = new Editor({
    ...rust,
    submit: async (intent, page) => {
      const edit = editOf(intent);
      if (!edit) return rust.submit(intent, page);
      attempts.push(intent);
      if (attempts.length === 1) {
        const active = state(editor);
        const replaced = await rust.submit(
          {
            ...intent,
            operation: "00000000000000000000000000000001",
            action: {
              do: "edit",
              edits: [
                { do: "deleteNote", note: edit.to },
                {
                  do: "insertFret",
                  at: { staff: active.page.staff, voice: page.voice, measure: currentStop(active).measure, onset: "1" },
                  value: active.step,
                  stop: { string: 1, fret: 0 },
                },
              ],
            },
          },
          page,
        );
        expect(replaced.reply.result).toBe("done");
      }
      const result = await rust.submit(intent, page);
      if (attempts.length === 2) throw new Error("Lost acknowledgment.");
      return result;
    },
  });
  await makeQuarters(editor);
  const old = selectTie(editor);
  await toggle(editor);
  expect(state(editor).problem).toMatchObject({ kind: "refused", message: expect.stringContaining("try Tie again") });
  expect(selectedNote(state(editor))?.tieTo).toBeUndefined();
  await editor.perform({ do: "confirm" });
  expect(attempts).toHaveLength(1);
  const replacement = selectTie(editor);
  expect(replacement.edit.to).not.toBe(old.edit.to);

  await toggle(editor);
  expect(attempts).toHaveLength(3);
  expect(attempts[2]).toBe(attempts[1]);
  expect(selectedNote(state(editor))).toMatchObject({ note: old.edit.from, tieTo: replacement.edit.to });
  await editor.perform({ do: "undo" });
  expect(selectedNote(state(editor))?.tieTo).toBeUndefined();
});

test("only an acknowledged revision disposes an ongoing preview through the editor", async () => {
  const preview = vi.fn(async () => {
    throw new Error("The fake player owns playback.");
  });
  const dispose = vi.fn();
  const editor = new Editor({ ...rust, preview }, (_prepare, changed) => ({
    play: async () => changed({ phase: "playing", bar: 1, progress: 0, message: null }),
    dispose,
  }));
  await makeQuarters(editor);
  await editor.play();
  expect(editor.playback().phase).toBe("playing");
  const request = selectTie(editor);
  await editor.perform(request, request.basis.page.score, () => false);
  expect(dispose).not.toHaveBeenCalled();

  await toggle(editor);
  expect(editor.playback().phase).toBe("idle");
  expect(dispose).toHaveBeenCalledOnce();
  expect(preview).not.toHaveBeenCalled();
});

async function selectMiddleOfTieChain(editor: Editor) {
  await makeQuarters(editor);
  expect(incomingTieGesture(state(editor))).toBeNull();
  await toggle(editor);
  await editor.perform({ do: "time", by: 1 });
  await toggle(editor);
  const incoming = incomingTieGesture(state(editor));
  if (!incoming) throw new Error("Missing the middle tone's incoming edge.");
  return incoming;
}

test("an incoming gesture requires its exact selected endpoint, action, basis and drawing", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  const incoming = await selectMiddleOfTieChain(editor);
  const { basis, edit } = incoming;
  const visible = () => true;
  const score = basis.page.score;
  const tail = tieGesture(basis)?.edit.to;
  if (!tail) throw new Error("Missing the middle tone's outgoing edge.");
  submit.mockClear();

  await editor.perform(incoming, score);
  await editor.perform(incoming, score, () => false);
  await editor.perform({ ...incoming, endpoint: "from" }, score, visible);
  for (const changed of [{ enabled: true }, { from: tail }, { to: tail }]) {
    await editor.perform({ ...incoming, edit: { ...edit, ...changed } }, score, visible);
  }
  let placed = true;
  const retired = editor.perform(incoming, score, () => placed);
  placed = false;
  await retired;
  expect(submit).not.toHaveBeenCalled();

  const move = editor.perform({ do: "time", by: 1 });
  await editor.perform(incoming, score, visible);
  await move;
  const tailGesture = incomingTieGesture(state(editor));
  expect(tieGesture(state(editor))).toBeNull();
  expect(tailGesture?.edit).toEqual({ do: "setTie", from: edit.to, to: tail, enabled: false });
  await editor.perform(incoming, score, visible);
  expect(submit).not.toHaveBeenCalled();
  if (!tailGesture) throw new Error("Missing the tail tone's incoming edge.");
  await editor.perform(tailGesture, tailGesture.basis.page.score, visible);
  expect(submit.mock.calls.map(([intent]) => editOf(intent))).toEqual([tailGesture.edit]);
  const acknowledged = state(editor);
  const revision = String(BigInt(tailGesture.basis.page.score.revision) + 1n);
  expect(acknowledged.page.score.revision).toBe(revision);
  expect(selectedNote(acknowledged)).toMatchObject({ note: tail });
  expect(selectedNote(acknowledged)?.tieFrom).toBeUndefined();
  expect(quarters(editor)[1]).toMatchObject({ note: edit.to, tieFrom: edit.from });
  expect(acknowledged.noteInputRevision).toBe(tailGesture.basis.noteInputRevision);
  expect(acknowledged.noteInputRevision).not.toBe(revision);
});

test("an incoming edit reconciles a committed removal at its destination after all replies are lost", async () => {
  const attempts: Intent[] = [];
  let losing = false;
  const editor = new Editor({
    ...rust,
    submit: async (intent, page) => {
      const result = await rust.submit(intent, page);
      if (losing && editOf(intent)) {
        expect(result.reply.result).toBe("done");
        attempts.push(intent);
        throw new Error("Lost incoming tie reply.");
      }
      return result;
    },
  });
  const incoming = await selectMiddleOfTieChain(editor);
  const outgoing = selectedNote(incoming.basis)?.tieTo;
  losing = true;
  await editor.perform(incoming, incoming.basis.page.score, () => true);
  expect(state(editor).problem?.kind).toBe("lost");
  expect(attempts).toHaveLength(3);
  const [first] = attempts;
  if (!first) throw new Error("Missing the original request.");
  expect(attempts.every((intent) => intent === first)).toBe(true);
  await editor.perform({ do: "cancel" });
  const recovered = state(editor);
  const revision = String(BigInt(incoming.basis.page.score.revision) + 1n);
  expect(recovered.page.score.revision).toBe(revision);
  expect(recovered.page.lastOperation).toBe(first.operation);
  expect(selectedNote(recovered)).toMatchObject({ note: incoming.edit.to, tieTo: outgoing });
  expect(selectedNote(recovered)?.tieFrom).toBeUndefined();
  expect(recovered.noteInputRevision).toBe(incoming.basis.noteInputRevision);
  expect(recovered.noteInputRevision).not.toBe(revision);
  losing = false;
  await editor.perform({ do: "undo" });
  expect(selectedNote(state(editor))).toMatchObject({
    note: incoming.edit.to,
    tieFrom: incoming.edit.from,
    tieTo: outgoing,
  });
  expect(state(editor).page.canRedo).toBe(true);
});
