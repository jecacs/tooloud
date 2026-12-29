import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setImmediate } from "node:timers/promises";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  currentCell,
  Editor,
  selectedNote,
  techniqueEdit,
  tieGesture,
  tremoloBarVibratoGesture,
  vibratoGesture,
} from "../src/editor/editor.ts";
import { CallError } from "../src/session/port.ts";
import { PROJECT_REPLY_MS, type Submitted } from "../src/session/protocol.ts";
import { DocumentDesk } from "../src/workspace/DocumentDesk.ts";
import { deferred, enterFret, operation, startManagedRust, state } from "./guitar-test.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

async function chord(editor: Editor) {
  await editor.open("guitarDuo");
  return addSibling(editor);
}

async function addSibling(editor: Editor) {
  const { score } = state(editor).page;
  const guitar = score.parts[1]?.staves[0]?.staff;
  if (!guitar) throw new Error("Missing second guitar.");
  expect(await editor.selectTrack(guitar, score)).toBe(true);
  await editor.perform({ do: "line", by: -1 });
  await enterFret(editor, 1);
  const active = state(editor);
  const cell = currentCell(active);
  const lower = selectedNote(active);
  if (!lower || cell.kind !== "notes" || cell.notes.length !== 2) throw new Error("Missing two-string chord.");
  return { cell, lower };
}

function choose(editor: Editor, strength: "slight" | "wide") {
  const active = state(editor);
  const gesture = tremoloBarVibratoGesture(active, strength);
  if (!gesture) throw new Error("Missing tremolo-bar gesture.");
  return editor.perform(gesture, active.page.score, () => true);
}

test("the selected sibling anchors the gesture and the whole chord owns its width", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  const { cell, lower } = await chord(editor);
  const noteMark = vibratoGesture(state(editor), "slight");
  if (!noteMark) throw new Error("Missing note vibrato gesture.");
  await editor.perform(noteMark, state(editor).page.score, () => true);
  submit.mockClear();

  const active = state(editor);
  const gesture = tremoloBarVibratoGesture(active, "wide");
  const upper = cell.notes[0];
  if (!gesture || !upper) throw new Error("Missing eligible chord.");
  await editor.perform({ ...gesture, note: upper.note }, active.page.score, () => true);
  await editor.perform({ ...gesture, event: "other-event" }, active.page.score, () => true);
  await editor.perform({ ...gesture, vibrato: "off" }, active.page.score, () => true);
  await editor.perform(gesture, active.page.score, () => false);
  const typed = editor.perform({ do: "digit", digit: 1 });
  await editor.perform(gesture, active.page.score, () => true);
  await typed;
  expect(tremoloBarVibratoGesture(state(editor), "wide")).toBeNull();
  await editor.perform({ do: "cancel" });
  await editor.perform({ do: "extendBeats", by: 1 }, state(editor).page.score);
  expect(state(editor).range?.kind).toBe("beats");
  expect(tremoloBarVibratoGesture(state(editor), "wide")).toBeNull();
  editor.clearRange();
  expect(submit).not.toHaveBeenCalled();

  await choose(editor, "wide");
  expect(currentCell(state(editor))).toEqual({
    ...cell,
    notes: [upper, { ...lower, vibrato: "slight" }],
    tremoloBarVibrato: "wide",
  });
  expect(selectedNote(state(editor))?.note).toBe(lower.note);
  await editor.perform({ do: "line", by: 1 });
  expect(selectedNote(state(editor))?.note).toBe(upper.note);
  await choose(editor, "slight");
  expect(currentCell(state(editor))).toMatchObject({ event: cell.event, tremoloBarVibrato: "slight" });
  await choose(editor, "slight");
  expect(currentCell(state(editor))).toEqual({ ...cell, notes: [upper, { ...lower, vibrato: "slight" }] });
  expect(submit.mock.calls.map(([{ action }]) => action)).toEqual(
    ["wide", "slight", "off"].map((vibrato) => ({
      do: "edit",
      edits: [{ do: "setTremoloBarVibrato", event: cell.event, vibrato }],
    })),
  );
  await editor.perform({ do: "undo" });
  expect(currentCell(state(editor))).toMatchObject({ event: cell.event, tremoloBarVibrato: "slight" });
  await editor.perform({ do: "time", by: 1 });
  expect(selectedNote(state(editor))?.stop).toEqual(upper.stop);
  expect(currentCell(state(editor))).not.toHaveProperty("tremoloBarVibrato");
});

test("a sounding sibling keeps the gesture eligible, while an actual tie or all-Dead chord closes it", async () => {
  const editor = new Editor(rust);
  const { lower } = await chord(editor);
  const markDead = async () => {
    const active = state(editor);
    const gesture = techniqueEdit(active, "dead");
    if (!gesture) throw new Error("Missing Dead technique.");
    await editor.perform(gesture, active.page.score, () => true);
  };
  await markDead();
  await choose(editor, "wide");
  expect(selectedNote(state(editor))).toEqual({ ...lower, articulation: "dead" });
  await editor.perform({ do: "line", by: 1 });
  const marked = state(editor);
  await markDead();
  expect(state(editor).problem).toMatchObject({ kind: "refused", message: expect.stringMatching(/tremolo.bar/i) });
  expect(state(editor).page.score.revision).toBe(marked.page.score.revision);
  const tie = tieGesture(state(editor));
  if (!tie) throw new Error("Expected the existing tie candidate on the marked attack.");
  await editor.perform(tie, state(editor).page.score, () => true);
  expect(state(editor).problem).toMatchObject({ kind: "refused", message: expect.stringMatching(/tremolo.bar/i) });
  expect(currentCell(state(editor))).toMatchObject({ tremoloBarVibrato: "wide" });

  await choose(editor, "wide");
  await markDead();
  expect(tremoloBarVibratoGesture(state(editor), "slight")).toBeNull();
  await markDead();
  const plain = state(editor);
  const createTie = tieGesture(plain);
  if (!createTie) throw new Error("Missing tie after clearing.");
  await editor.perform(createTie, plain.page.score, () => true);
  await editor.perform({ do: "line", by: -1 });
  expect(selectedNote(state(editor))?.note).toBe(lower.note);
  expect(tremoloBarVibratoGesture(state(editor), "wide")).toBeNull();

  const hidden = structuredClone(state(editor));
  const cell = currentCell(hidden);
  if (cell.kind !== "notes" || !cell.notes[0]?.tieTo) throw new Error("Missing sibling tie.");
  Reflect.deleteProperty(cell.notes[0], "tieTo");
  Object.assign(cell.notes[0], { tieEndpoint: true });
  expect(tremoloBarVibratoGesture(hidden, "wide")).toBeNull();
});

test("a stale clear names the originating width and does not retry on a changed attack", async () => {
  const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
    const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
    if (edit?.do === "setTremoloBarVibrato" && edit.vibrato === "off") {
      if (!anchor) throw new Error("Missing competing edit's tone.");
      const competing = await rust.submit(
        {
          ...intent,
          operation: operation(),
          action: { do: "edit", edits: [{ do: "changeFret", note: anchor, stop: { string: 2, fret: 5 } }] },
        },
        request,
      );
      expect(competing.reply.result).toBe("done");
    }
    return rust.submit(intent, request);
  });
  const editor = new Editor({ ...rust, submit });
  const { lower } = await chord(editor);
  const anchor = lower.note;
  submit.mockClear();
  await choose(editor, "wide");
  await choose(editor, "wide");
  expect(state(editor).problem).toMatchObject({
    kind: "refused",
    message: expect.stringContaining("try Wide tremolo-bar vibrato again"),
  });
  expect(selectedNote(state(editor))?.stop).toEqual({ string: 2, fret: 5 });
  expect(currentCell(state(editor))).toMatchObject({ tremoloBarVibrato: "wide" });
  await editor.perform({ do: "confirm" });
  expect(submit).toHaveBeenCalledTimes(2);
});

test("a failed replacement keeps the acknowledged event and caret on the original score", async () => {
  const sent = deferred<void>();
  const finish = deferred<void>();
  const editor = new Editor({
    ...rust,
    open: (score, page) => {
      if (score === "piano") throw new CallError("fixture", "The replacement score is unavailable.");
      return rust.open(score, page);
    },
    submit: async (intent, request) => {
      const result = await rust.submit(intent, request);
      if (intent.action.do === "edit" && intent.action.edits[0]?.do === "setTremoloBarVibrato") {
        expect(result.reply.result).toBe("done");
        sent.resolve();
        await finish.promise;
      }
      return result;
    },
  });
  const { cell, lower } = await chord(editor);
  const pending = choose(editor, "wide");
  await sent.promise;
  const opening = expect(editor.open("piano")).rejects.toThrow("The replacement score is unavailable.");
  finish.resolve();
  await Promise.all([pending, opening]);
  expect(state(editor).score).toBe("guitarDuo");
  expect(currentCell(state(editor))).toEqual({ ...cell, tremoloBarVibrato: "wide" });
  expect(selectedNote(state(editor))?.note).toBe(lower.note);
  await editor.perform({ do: "undo" });
  expect(currentCell(state(editor))).toEqual(cell);
});

test("an away-and-back gesture expires and a lost acknowledgement retries only the original event operation", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-tremolo-bar-tabs-"));
  const port = startManagedRust(library);
  const first = deferred<void>();
  const late = deferred<Submitted>();
  let committed: Promise<Submitted> | undefined;
  let pending: Promise<void> | undefined;
  let origin: Editor | undefined;
  try {
    const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
      if (intent.action.do !== "edit" || intent.action.edits[0]?.do !== "setTremoloBarVibrato") {
        return port.submit(intent, request);
      }
      committed ??= port.submit(intent, request);
      await committed;
      first.resolve();
      return late.promise;
    });
    const desk = new DocumentDesk({ ...port, submit });
    await desk.open("piano");
    const other = desk.state().active;
    await desk.open("guitarDuo");
    const document = desk.state().active;
    if (!other || !document || document === other) throw new Error("Missing two score tabs.");
    origin = document.editor;
    const { cell, lower } = await addSibling(origin);
    const otherPage = state(other.editor).page;
    submit.mockClear();

    const queued = choose(origin, "wide");
    expect(desk.select(other.id)).toBe(true);
    expect(desk.select(document.id)).toBe(true);
    await queued;
    expect(submit).not.toHaveBeenCalled();

    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    pending = choose(origin, "wide");
    await first.promise;
    expect(desk.select(other.id)).toBe(false);
    await vi.advanceTimersByTimeAsync(3 * PROJECT_REPLY_MS);
    await pending;
    expect(state(origin).problem?.kind).toBe("lost");
    const intents = submit.mock.calls.map(([intent]) => intent);
    expect(intents).toHaveLength(3);
    expect(intents.every((intent) => intent === intents[0])).toBe(true);
    expect(intents[0]).toMatchObject({
      session: document.id,
      action: { do: "edit", edits: [{ do: "setTremoloBarVibrato", event: cell.event, vibrato: "wide" }] },
    });
    vi.useRealTimers();
    await origin.perform({ do: "cancel" });
    expect(currentCell(state(origin))).toEqual({ ...cell, tremoloBarVibrato: "wide" });
    expect(selectedNote(state(origin))?.note).toBe(lower.note);
    const reconciled = state(origin);
    expect(desk.select(other.id)).toBe(true);
    if (!committed) throw new Error("Missing committed tremolo-bar acknowledgement.");
    late.resolve(await committed);
    await Promise.all(submit.mock.results.map(({ value }) => value));
    await setImmediate();
    expect(state(origin)).toBe(reconciled);
    expect(state(other.editor).page).toBe(otherPage);
  } finally {
    if (committed) late.resolve(await committed);
    if (vi.isFakeTimers()) {
      await vi.advanceTimersByTimeAsync(3 * PROJECT_REPLY_MS);
      vi.useRealTimers();
    }
    await pending;
    if (origin && state(origin).problem?.kind === "lost") await origin.perform({ do: "cancel" });
    port.end();
    await port.exited;
    await rm(library, { recursive: true, force: true });
  }
});
