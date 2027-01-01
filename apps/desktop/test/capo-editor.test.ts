import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  capoTarget,
  currentBar,
  currentCell,
  currentStop,
  Editor,
  electricTuningTarget,
  pitchAtCaret,
  selectedNote,
} from "../src/editor/editor.ts";
import { parseOpenPitch } from "../src/editor/tuning.ts";
import { PROJECT_REPLY_MS } from "../src/session/protocol.ts";
import { DocumentDesk } from "../src/workspace/DocumentDesk.ts";
import { deferred, enterFret, operation, requestFor, startManagedRust, state, structure } from "./guitar-test.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

function draft(editor: Editor) {
  const basis = editor.beginCapo(state(editor));
  if (!basis) throw new Error("Missing capo draft.");
  return basis;
}

function active(desk: DocumentDesk) {
  const document = desk.state().active;
  if (!document) throw new Error("Missing active document.");
  return document;
}

test("capo choices are tied to the proposed fret and policy and preserve the ordinary guitar's note", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  await enterFret(editor, 0);
  const before = state(editor);
  const note = before.selected;
  if (!note) throw new Error("Missing open E.");
  const basis = draft(editor);
  expect(basis).toMatchObject({ mode: "capo", capo: 0, highestFret: 22 });
  expect(electricTuningTarget(before)).toBeNull();
  expect(await editor.applyTuning(basis, basis.tuning, "frets", [])).toMatchObject({ kind: "refused" });
  expect(await editor.applyCapo(basis, 23, "pitches", [])).toMatchObject({ kind: "refused" });
  submit.mockClear();
  const choice = [{ note, string: 2 }];
  expect(await editor.applyCapo(basis, 2, "pitches", [])).toMatchObject({
    kind: "refused",
    retuneChoices: [
      {
        note,
        stops: [
          { string: 2, fret: 3 },
          { string: 3, fret: 7 },
          { string: 4, fret: 12 },
          { string: 5, fret: 17 },
        ],
      },
    ],
  });
  expect(await editor.applyCapo(basis, 3, "pitches", choice)).toMatchObject({ kind: "refused" });
  expect(await editor.applyCapo(basis, 2, "pitches", choice)).toMatchObject({ kind: "refused" });
  expect(submit).toHaveBeenCalledTimes(1);
  await editor.applyCapo(basis, 2, "pitches", []);
  expect(await editor.applyCapo(basis, 2, "pitches", choice)).toEqual({ kind: "applied" });
  expect(editor.finishTuning(basis)).toBe(true);
  expect(selectedNote(state(editor))).toMatchObject({ note, midi: 64, stop: { string: 2, fret: 3 } });
  expect(capoTarget(state(editor))?.instrument).toMatchObject({ capo: 2, highestFret: 22 });
  expect(currentStop(state(editor))).toEqual(currentStop(before));

  await editor.perform({ do: "undo" });
  expect(selectedNote(state(editor))).toMatchObject({ note, midi: 64, stop: { string: 1, fret: 0 } });
  await editor.perform({ do: "redo" });
  expect(selectedNote(state(editor))).toMatchObject({ note, midi: 64, stop: { string: 2, fret: 3 } });
  const removal = draft(editor);
  expect(await editor.applyCapo(removal, 0, "frets", [])).toEqual({ kind: "applied" });
  expect(editor.finishTuning(removal)).toBe(true);
  expect(selectedNote(state(editor))).toMatchObject({ note, midi: 62, stop: { string: 2, fret: 3 } });
});

test("an out-of-range stop refuses atomically, while a capo at the top leaves fret zero", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  await enterFret(editor, 22);
  const before = state(editor);
  const basis = draft(editor);
  expect(await editor.applyCapo(basis, 1, "frets", [])).toMatchObject({ kind: "refused" });
  expect(state(editor).page).toBe(before.page);
  expect(editor.finishTuning(basis)).toBe(true);
  await editor.perform({ do: "undo" });
  const blank = draft(editor);
  expect(await editor.applyCapo(blank, 22, "frets", [])).toEqual({ kind: "applied" });
  expect(editor.finishTuning(blank)).toBe(true);
  await enterFret(editor, 0);
  expect(selectedNote(state(editor))).toMatchObject({ midi: 86, stop: { string: 1, fret: 0 } });
});

test("a saved capoed guitar keeps its separate tuning edits and reopens from a fresh writer", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-capo-"));
  let writer = startManagedRust(library);
  try {
    const desk = new DocumentDesk(writer);
    await desk.open("electricGuitar9");
    const { editor, id } = active(desk);
    await enterFret(editor, 4);
    await desk.save(id);
    const saved = state(editor).page.project?.id;
    if (!saved) throw new Error("The test score was not saved.");
    const first = draft(editor);
    expect(await editor.applyCapo(first, 2, "pitches", [])).toEqual({ kind: "applied" });
    expect(editor.finishTuning(first)).toBe(true);
    expect(selectedNote(state(editor))).toMatchObject({ midi: 68, stop: { string: 1, fret: 2 } });
    const tuning = editor.beginTuning(state(editor));
    const low = parseOpenPitch("D1");
    if (!tuning || !low) throw new Error("Missing tuning for the capoed electric guitar.");
    expect(tuning).toMatchObject({ mode: "tuning", capo: 2 });
    expect(await editor.applyCapo(tuning, 4, "frets", [])).toMatchObject({ kind: "refused" });
    expect(await editor.applyTuning(tuning, [...tuning.tuning.slice(0, 8), low], "frets", [])).toEqual({
      kind: "applied",
    });
    expect(editor.finishTuning(tuning)).toBe(true);
    const second = draft(editor);
    expect(await editor.applyCapo(second, 3, "frets", [])).toEqual({ kind: "applied" });
    expect(editor.finishTuning(second)).toBe(true);
    expect(selectedNote(state(editor))).toMatchObject({ midi: 69, stop: { string: 1, fret: 2 } });
    await desk.save(id);
    const stamp = state(editor).page.score.session;
    await editor.closeDocument(false, false, false);
    writer.end();
    await writer.exited;

    writer = startManagedRust(library);
    const reader = new DocumentDesk(writer);
    await reader.open("guitar");
    await active(reader).editor.openProject(saved);
    const reopened = state(active(reader).editor);
    expect(reopened.page.score.session).not.toBe(stamp);
    expect(reopened.page).toMatchObject({ canUndo: false, canRedo: false, project: { id: saved, dirty: false } });
    expect(capoTarget(reopened)?.instrument).toMatchObject({ capo: 3, highestFret: 24 });
    expect(capoTarget(reopened)?.instrument.strings[8]?.open).toEqual(low);
    expect(selectedNote(reopened)).toMatchObject({ midi: 69, stop: { string: 1, fret: 2 } });
  } finally {
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true, force: true });
  }
});

test("both copy tokens survive an independent setup change and become valid again after Undo", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitarDuo");
  await editor.bars("copy");
  const copy = state(editor).page.clipboard;
  await editor.passage("copy");
  const beatCopy = await submit.mock.results.at(-1)?.value;
  expect(copy?.token).toBeTruthy();
  expect(beatCopy?.beatClipboard?.token).toBeTruthy();
  const basis = draft(editor);
  expect(await editor.applyCapo(basis, 2, "frets", [])).toEqual({ kind: "applied" });
  expect(editor.finishTuning(basis)).toBe(true);
  expect(state(editor).page.clipboard).toEqual(copy);
  expect(editor.hasPassageClipboard()).toBe(true);
  const revision = state(editor).page.score.revision;
  const checkPaste = async (family: "beats" | "bars", bar: number, refusal?: string) => {
    await editor.perform({ do: "goto", bar });
    const before = state(editor);
    const count = submit.mock.calls.length;
    if (family === "beats") await editor.passage("paste");
    else await editor.bars("paste");

    expect(submit).toHaveBeenCalledTimes(count + 1);
    const action = submit.mock.calls[count]?.[0].action;
    const target = { measure: currentStop(before).measure, number: bar };
    if (family === "beats") {
      expect(action).toMatchObject({
        do: "beats",
        passage: { command: "paste", clipboard: beatCopy?.beatClipboard?.token, at: { bar: target, onset: "0" } },
      });
    } else {
      expect(action).toMatchObject({
        do: "bars",
        command: "paste",
        clipboard: copy?.token,
        from: target,
        to: target,
      });
    }
    const result = await submit.mock.results[count]?.value;
    if (refusal) {
      expect(result?.reply).toMatchObject({ result: "refused", refusal: { reason: refusal } });
      expect(state(editor).page.score.revision).toBe(revision);
      expect(state(editor).page.canRedo).toBe(false);
    } else {
      expect(result?.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
      expect(state(editor).page).toMatchObject({ canUndo: true, canRedo: false });
      expect(currentStop(state(editor))).toMatchObject({ number: bar, onset: "0" });
      expect(currentCell(state(editor))).toMatchObject({
        kind: "notes",
        notes: [{ midi: 64, stop: { string: 1, fret: 0 } }],
      });
    }
  };

  await checkPaste("beats", 2, "beatInstrumentMismatch");
  await checkPaste("bars", 2, "clipboardTuningChanged");
  await editor.perform({ do: "undo" });
  expect(state(editor).page).toMatchObject({
    clipboard: copy,
    score: { revision: String(BigInt(revision) + 1n) },
    canRedo: true,
  });
  expect(editor.hasPassageClipboard()).toBe(true);
  await checkPaste("bars", 2);
  await checkPaste("beats", 3);
  const a = currentCell(state(editor));
  expect(a.kind).toBe("notes");
  if (a.kind !== "notes") throw new Error("Missing pasted beat.");
  await editor.perform({ do: "undo" });
  expect(state(editor).page.canRedo).toBe(true);
  expect(currentCell(state(editor)).kind).not.toBe("notes");
  await editor.perform({ do: "goto", bar: 2 });
  const b = currentCell(state(editor));
  if (b.kind !== "notes") throw new Error("Undo removed the earlier bar paste.");
  expect(b.notes).toHaveLength(1);
  expect(b.notes[0]?.note).not.toBe(a.notes[0]?.note);
  const calls = submit.mock.calls.map(([intent]) => intent.action);
  expect(calls.filter((action) => action.do === "bars" && action.command === "copy")).toHaveLength(1);
  expect(calls.filter((action) => action.do === "beats" && action.passage.command === "copy")).toHaveLength(1);
});

test("the desk keeps a second editor's pending fret while a structural draft holds the active tab", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-tabs-"));
  const writer = startManagedRust(library);
  try {
    const desk = new DocumentDesk(writer);
    await desk.open("guitar");
    const first = active(desk);
    await first.editor.perform({ do: "digit", digit: 1 });
    await desk.open("guitarDuo");
    const second = active(desk);
    const part = state(second.editor).page.score.parts[0]?.part;
    if (!part) throw new Error("Missing active part.");
    const draft = second.editor.beginStructure(state(second.editor), { do: "deletePart", part, confirmed: true });
    if (!draft) throw new Error("Missing track draft.");
    await desk.open("guitar");
    expect(desk.state().items).toHaveLength(2);
    await desk.save(second.id);
    expect(state(second.editor).page.project).toBeUndefined();
    expect(active(desk)).toBe(second);
    expect(second.editor.finishStructure(draft)).toBe(true);
    const removed = await structure(second.editor, { do: "deletePart", part, confirmed: true });
    expect(removed.result).toEqual({ kind: "applied" });
    expect(second.editor.finishStructure(removed.draft)).toBe(true);
    expect(state(first.editor)).toMatchObject({ typed: "1", page: { canUndo: false } });
  } finally {
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true, force: true });
  }
});

test("a fresh capo proposal conflicts when Rust retired its original track before dispatch", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitarDuo");
  const second = state(editor).page.score.parts[1]?.staves[0]?.staff;
  if (!second) throw new Error("Missing second staff.");
  expect(await editor.selectTrack(second, state(editor).page.score)).toBe(true);
  await editor.perform({ do: "goto", bar: 2 });
  await editor.perform({ do: "time", by: 1 });
  const original = state(editor);
  const basis = draft(editor);
  const { measure, onset } = currentStop(original);
  const originalRequest = { ...requestFor(original.page), caret: { measure, onset } };
  const peer = await rust.submit(
    {
      session: basis.session,
      expected: basis.revision,
      operation: operation(),
      action: { do: "deletePart", part: basis.part, confirmed: true },
    },
    originalRequest,
  );
  expect(peer.reply.result).toBe("done");
  expect(await editor.applyCapo(basis, 2, "frets", [])).toMatchObject({ kind: "conflict" });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(submit.mock.calls[0]?.[1]).toEqual(originalRequest);
  expect(state(editor).page).toMatchObject({
    staff: peer.page.staff,
    voice: 1,
    lastOperation: peer.page.lastOperation,
    score: { revision: peer.page.score.revision },
  });
  expect(currentStop(state(editor))).toMatchObject({ measure: currentStop(original).measure, onset: "1" });
  expect(editor.finishTuning(basis)).toBe(true);
  await enterFret(editor, 7);
  expect(selectedNote(state(editor))).toMatchObject({ stop: { string: 1, fret: 7 } });
  expect(submit.mock.calls[1]?.[0].expected).toBe(peer.page.score.revision);
});

test.each([
  { score: "guitar", capo: 2, place: 4, pitch: { step: "B", octave: 4, alteration: 0 }, midi: 59, fret: 17 },
  { score: "guitar", capo: 19, place: 4, pitch: { step: "B", octave: 4, alteration: 0 }, midi: 59, fret: 0 },
  { score: "guitar", capo: 20, place: 5, pitch: { step: "C", octave: 5, alteration: 0 }, midi: 60, fret: 0 },
  { score: "guitar", capo: 21, place: 5, pitch: { step: "C", octave: 5, alteration: 1 }, midi: 61, fret: 0 },
  { score: "guitar", capo: 22, place: 6, pitch: { step: "D", octave: 5, alteration: 0 }, midi: 62, fret: 0 },
  { score: "electricGuitar6", capo: 22, place: 6, pitch: { step: "D", octave: 5, alteration: 0 }, midi: 62, fret: 0 },
] as const)(
  "reopening blank $score at capo $capo keeps a usable staff keyboard pitch",
  async ({ score, capo, place, pitch, midi, fret }) => {
    const library = await mkdtemp(join(tmpdir(), "too-loud-capo-placement-"));
    let writer = startManagedRust(library);
    try {
      const desk = new DocumentDesk(writer);
      await desk.open(score);
      const { editor, id } = active(desk);
      const basis = draft(editor);
      expect(await editor.applyCapo(basis, capo, "frets", [])).toEqual({ kind: "applied" });
      expect(editor.finishTuning(basis)).toBe(true);
      await editor.perform({ do: "view", view: "staff" });
      expect(state(editor).place).toBe(place);
      expect(pitchAtCaret(state(editor))).toEqual(pitch);
      await desk.save(id);
      const saved = state(editor).page.project?.id;
      if (!saved) throw new Error("The test score was not saved.");
      const session = state(editor).page.score.session;
      await editor.closeDocument(false, false, false);
      writer.end();
      await writer.exited;

      writer = startManagedRust(library);
      const submit = vi.fn(writer.submit);
      const reader = new DocumentDesk({ ...writer, submit });
      await reader.open("guitar");
      await active(reader).editor.openProject(saved);
      const reopened = active(reader).editor;
      const start = state(reopened);
      expect(start.page.score.session).not.toBe(session);
      expect(start).toMatchObject({
        view: "tab",
        string: 1,
        page: { voice: 1, canUndo: false, canRedo: false, project: { id: saved, dirty: false } },
      });
      expect(capoTarget(start)?.instrument.capo).toBe(capo);
      for (let string = 1; string < 6; string += 1) await reopened.perform({ do: "line", by: -1 });
      expect(state(reopened).string).toBe(6);
      await reopened.perform({ do: "view", view: "staff" });
      const before = state(reopened);
      expect(currentCell(before).kind).toBe("space");
      expect(before).toMatchObject({ view: "staff", string: 6, place });
      expect(currentBar(before).ladder).toContainEqual({ place, pitch });
      expect(pitchAtCaret(before)).toEqual(pitch);
      await reopened.perform({ do: "line", by: 1 });
      expect(state(reopened).place).toBe(place + 1);
      await reopened.perform({ do: "line", by: -1 });
      expect(state(reopened).place).toBe(place);
      expect(pitchAtCaret(state(reopened))).toEqual(pitch);
      expect(state(reopened).page).toBe(start.page);
      expect(submit).not.toHaveBeenCalled();

      await reopened.perform({ do: "confirm" });
      expect(submit).toHaveBeenCalledTimes(1);
      expect(submit.mock.calls[0]?.[0].action).toMatchObject({
        do: "edit",
        edits: [{ do: "insertWritten", string: 6, pitch, at: { staff: start.page.staff, voice: 1 } }],
      });
      expect(selectedNote(state(reopened))).toMatchObject({ midi, written: pitch, stop: { string: 6, fret } });
      expect(state(reopened).page).toMatchObject({
        canUndo: true,
        canRedo: false,
        project: { id: saved, dirty: true },
      });
      await reopened.perform({ do: "undo" });
      expect(submit).toHaveBeenCalledTimes(2);
      expect(currentCell(state(reopened)).kind).toBe("space");
      expect(pitchAtCaret(state(reopened))).toEqual(pitch);
      expect(state(reopened).page).toMatchObject({
        canUndo: false,
        canRedo: true,
        project: { id: saved, dirty: false },
      });
    } finally {
      writer.end();
      await writer.exited;
      await rm(library, { recursive: true, force: true });
    }
  },
);

test("a blank upper voice keeps a legal place when navigating empty time under a high capo", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  const basis = draft(editor);
  expect(await editor.applyCapo(basis, 22, "frets", [])).toEqual({ kind: "applied" });
  expect(editor.finishTuning(basis)).toBe(true);
  const fourth = await structure(editor, { do: "addVoice", staff: state(editor).page.staff, voice: 4 });
  expect(fourth.result).toEqual({ kind: "applied" });
  expect(editor.finishStructure(fourth.draft)).toBe(true);
  await editor.perform({ do: "view", view: "staff" });
  const before = state(editor);
  await editor.perform({ do: "time", by: 1 });
  const after = state(editor);
  expect(after.page).toMatchObject({ voice: 4, score: { revision: before.page.score.revision } });
  expect(currentStop(after)).toMatchObject({ onset: "1" });
  expect(currentCell(after).kind).toBe("space");
  expect(pitchAtCaret(after)).toEqual({ step: "D", octave: 5, alteration: 0 });
});

test("a piano retains its staff position when navigating into an empty bar", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("piano");
  const before = state(editor);
  expect(before.view).toBe("staff");
  expect(pitchAtCaret(before)).toEqual({ step: "D", octave: 5, alteration: 0 });
  await editor.perform({ do: "goto", bar: 3 });
  expect(state(editor).place).toBe(before.place);
  expect(currentCell(state(editor)).kind).toBe("space");
  await editor.perform({ do: "line", by: 1 });
  expect(state(editor).place).toBe(before.place + 1);
  await editor.perform({ do: "line", by: -1 });
  expect(pitchAtCaret(state(editor))).toEqual({ step: "D", octave: 5, alteration: 0 });
  expect(submit).not.toHaveBeenCalled();
});

test.each([
  "malformed envelope",
  "wrong project during recovery",
  "secondary page without project",
  "secondary page with another project",
  "same-project secondary page",
] as const)("a mounted Undo retains the submitted owner with %s", async (variant) => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-undo-placement-"));
  const writer = startManagedRust(library);
  const started = deferred<void>();
  const release = deferred<void>();
  let holdingUndo = false;
  let changedPage = false;
  let ready = false;
  let countedUndo = 0;
  let placementReads = 0;
  const needsRecovery = variant === "malformed envelope" || variant === "wrong project during recovery";
  const desk = new DocumentDesk({
    ...writer,
    submit: async (intent, request) => {
      const result = await writer.submit(intent, request);
      if (!holdingUndo || intent.action.do !== "undo") return result;
      countedUndo += 1;
      changedPage = true;
      // Preserve the real receipt but make the returned window omit the old caret.
      const page = { ...result.page, stops: result.page.stops.filter((stop) => stop.number !== 2), caret: 0 };
      return { ...result, page };
    },
    read: async (session, request) => {
      const received = await writer.read(session, request);
      if (!changedPage) return received;
      placementReads += 1;
      if (ready || variant === "same-project secondary page") return received;
      const invalid = structuredClone(received);
      if (variant === "secondary page without project") {
        Reflect.deleteProperty(invalid, "project");
      } else if (variant === "secondary page with another project") {
        return { ...invalid, project: { id: "99", dirty: true } };
      } else if (variant === "wrong project during recovery" && placementReads > 1) {
        started.resolve();
        await release.promise;
        return { ...invalid, project: { id: "99", dirty: true } };
      } else {
        Reflect.deleteProperty(invalid, "scratchDirty");
      }
      return invalid;
    },
  });
  try {
    await desk.start();
    const { editor, id } = active(desk);
    const basis = draft(editor);
    expect(await editor.applyCapo(basis, 2, "frets", [])).toEqual({ kind: "applied" });
    expect(editor.finishTuning(basis)).toBe(true);
    if (variant !== "malformed envelope") await desk.save(id);
    await editor.perform({ do: "goto", bar: 2 });
    expect(currentStop(state(editor)).number).toBe(2);
    const original = state(editor).page;
    const project = original.project?.id;
    expect(project).toBe(variant === "malformed envelope" ? undefined : "1");
    holdingUndo = true;
    if (variant === "wrong project during recovery") {
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    }

    const undo = editor.perform({ do: "undo" });
    if (variant === "wrong project during recovery") {
      await started.promise;
      await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS - 1);
      expect(state(editor).page).toBe(original);
      expect(editor.documentCloseBlock()).toBeTruthy();
      release.resolve();
    }
    await undo;

    if (needsRecovery) {
      expect(state(editor).problem?.kind).toBe("lost");
      expect(state(editor).page).toBe(original);
      expect(editor.documentCloseBlock()).toMatch(/decision/i);
      await desk.requestClose(id);
      expect(desk.state().active?.id).toBe(id);
      expect(desk.state().closing).toBe(false);
      ready = true;
      await editor.perform({ do: "confirm" });
    }
    expect(placementReads).toBeGreaterThan(0);
    expect(countedUndo).toBe(1);
    expect(state(editor).page).toMatchObject({
      score: { session: original.score.session, revision: "2" },
      canUndo: false,
      canRedo: true,
    });
    expect(state(editor).page.project?.id).toBe(project);
    expect(currentStop(state(editor)).number).toBe(needsRecovery || variant === "same-project secondary page" ? 2 : 1);
    expect(state(editor).problem).toBeNull();
    expect(editor.documentCloseBlock()).toBeNull();
  } finally {
    release.resolve();
    if (variant === "wrong project during recovery") vi.useRealTimers();
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true, force: true });
  }
});
