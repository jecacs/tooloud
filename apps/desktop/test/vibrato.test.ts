import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setImmediate } from "node:timers/promises";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { currentCell, Editor, selectedNote, techniqueEdit, tieGesture, vibratoGesture } from "../src/editor/editor.ts";
import { CallError } from "../src/session/port.ts";
import { type Intent, type Page, PROJECT_REPLY_MS, type Submitted } from "../src/session/protocol.ts";
import { DocumentDesk } from "../src/workspace/DocumentDesk.ts";
import { deferred, enterFret, operation, startManagedRust, state } from "./guitar-test.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

async function duo(editor: Editor) {
  await editor.open("guitarDuo");
  return secondGuitar(editor);
}

async function secondGuitar(editor: Editor) {
  const { score } = state(editor).page;
  const staff = score.parts[1]?.staves[0]?.staff;
  if (!staff) throw new Error("Missing second guitar.");
  expect(await editor.selectTrack(staff, score)).toBe(true);
  const tone = selectedNote(state(editor));
  if (!tone) throw new Error("Missing opening E.");
  return tone;
}

function choose(editor: Editor, strength: "slight" | "wide") {
  const active = state(editor);
  const gesture = vibratoGesture(active, strength);
  if (!gesture) throw new Error("Missing vibrato gesture.");
  return editor.perform(gesture, active.page.score, () => true);
}

test("vibrato admits the exact strength and owner and clears only through the active control", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  const upper = await duo(editor);
  const mute = techniqueEdit(state(editor), "setPalmMute");
  if (!mute) throw new Error("Missing Palm mute gesture.");
  await editor.perform(mute, state(editor).page.score, () => true);
  expect(vibratoGesture(state(editor), "wide")).toBeNull();
  await editor.perform({ do: "line", by: -1 });
  await enterFret(editor, 1);
  const lower = selectedNote(state(editor));
  if (!lower) throw new Error("Missing opening C.");
  expect(lower.stop).toEqual({ string: 2, fret: 1 });
  submit.mockClear();

  const active = state(editor);
  const gesture = vibratoGesture(active, "slight");
  expect(gesture).toEqual({ do: "vibrato", note: lower.note, strength: "slight", vibrato: "slight" });
  if (!gesture) throw new Error("Missing initial gesture.");
  await editor.perform({ ...gesture, note: upper.note }, active.page.score, () => true);
  await editor.perform({ ...gesture, vibrato: "wide" }, active.page.score, () => true);
  await editor.perform({ ...gesture, vibrato: "off" }, active.page.score, () => true);
  expect(submit).not.toHaveBeenCalled();

  await choose(editor, "slight");
  expect(techniqueEdit(state(editor), "accent")).toBeNull();
  await choose(editor, "wide");
  expect(currentCell(state(editor))).toMatchObject({
    notes: [
      { ...upper, palmMute: true },
      { ...lower, vibrato: "wide" },
    ],
  });
  const marked = state(editor);
  const clear = vibratoGesture(marked, "wide");
  if (!clear) throw new Error("Missing clear gesture.");
  await editor.perform({ ...clear, strength: "slight" }, marked.page.score, () => true);
  expect(selectedNote(state(editor))?.vibrato).toBe("wide");
  await choose(editor, "wide");
  expect(selectedNote(state(editor))).toEqual(lower);
  expect(selectedNote(state(editor))).not.toHaveProperty("vibrato");
  expect(submit.mock.calls.map(([{ action }]) => action)).toEqual(
    ["slight", "wide", "off"].map((vibrato) => ({
      do: "edit",
      edits: [{ do: "setVibrato", note: lower.note, vibrato }],
    })),
  );
  await editor.perform({ do: "undo" });
  expect(selectedNote(state(editor))).toEqual({ ...lower, vibrato: "wide" });
  await editor.perform({ do: "redo" });
  expect(selectedNote(state(editor))).toEqual(lower);
});

test("a real beat range admits Palm mute when plain and refuses it when one tone has vibrato", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await duo(editor);
  await editor.perform({ do: "extendBeats", by: 1 }, state(editor).page.score);
  expect(state(editor).range?.kind).toBe("beats");
  expect(editor.canPassage("setPalmMute")).toBe(true);
  editor.clearRange();
  await choose(editor, "slight");
  await editor.perform({ do: "extendBeats", by: 1 }, state(editor).page.score);
  expect(state(editor).range?.kind).toBe("beats");
  expect(vibratoGesture(state(editor), "wide")).toBeNull();
  const before = state(editor).page;
  submit.mockClear();
  expect(editor.canPassage("setPalmMute")).toBe(false);
  await editor.passage("setPalmMute", () => true);
  expect(state(editor).barNotice).toMatch(/conflicting marks/);
  expect(state(editor).page).toBe(before);
  expect(submit).not.toHaveBeenCalled();
});

test("both endpoints block vibrato, while an attempted tie keeps the marked endpoint and returns a refusal", async () => {
  const editor = new Editor(rust);
  const first = await duo(editor);
  await choose(editor, "wide");
  const marked = state(editor);
  const rejected = tieGesture(marked);
  if (!rejected) throw new Error("Missing same-string tie target.");
  await editor.perform(rejected, marked.page.score, () => true);
  expect(state(editor).problem).toMatchObject({ kind: "refused", message: expect.stringMatching(/vibrato/i) });
  expect(selectedNote(state(editor))).toEqual({ ...first, vibrato: "wide" });
  expect(state(editor).page.score.revision).toBe(marked.page.score.revision);
  await choose(editor, "wide");
  const active = state(editor);
  const tie = tieGesture(active);
  if (!tie) throw new Error("Missing tie after clearing vibrato.");
  await editor.perform(tie, active.page.score, () => true);
  expect(vibratoGesture(state(editor), "slight")).toBeNull();
  await editor.perform({ do: "time", by: 1 });
  expect(selectedNote(state(editor))).toMatchObject({ note: tie.edit.to, tieFrom: first.note });
  expect(vibratoGesture(state(editor), "wide")).toBeNull();
});

test("hidden tie endpoints block both vibrato strengths while a plain tone in the nonlinear score accepts both", async () => {
  let nonlinear = false;
  const project = (page: Page) => {
    if (!nonlinear) return page;
    const projected = structuredClone(page);
    Object.assign(projected.score, { tieEditingUnavailable: true });
    const voice = projected.score.parts[1]?.staves[0]?.bars[0]?.voices[0];
    if (!voice) throw new Error("Missing the tied guitar's projection.");
    for (const cell of voice.cells) {
      if (cell.kind !== "notes") continue;
      for (const tone of cell.notes) {
        if (!tone.tieFrom && !tone.tieTo) continue;
        Object.assign(tone, { tieEndpoint: true });
        Reflect.deleteProperty(tone, "tieFrom");
        Reflect.deleteProperty(tone, "tieTo");
      }
    }
    return projected;
  };
  const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
    const result = await rust.submit(intent, request);
    return { ...result, page: project(result.page) };
  });
  const editor = new Editor({
    ...rust,
    submit,
    read: async (session, request) => project(await rust.read(session, request)),
  });
  const first = await duo(editor);
  const opening = state(editor);
  const tie = tieGesture(opening);
  if (!tie) throw new Error("Missing the source tie in the real score.");
  nonlinear = true;
  await editor.perform(tie, opening.page.score, () => true);
  submit.mockClear();

  for (const owner of [first.note, tie.edit.to]) {
    const tone = selectedNote(state(editor));
    expect(tone).toMatchObject({ note: owner, tieEndpoint: true });
    expect(tone).not.toHaveProperty("tieFrom");
    expect(tone).not.toHaveProperty("tieTo");
    expect(tone).not.toHaveProperty("tieCandidate");
    for (const strength of ["slight", "wide"] as const) {
      const active = state(editor);
      expect(active.page.score.tieEditingUnavailable).toBe(true);
      expect.soft(vibratoGesture(active, strength)).toBeNull();
      const attempt = { do: "vibrato", note: owner, strength, vibrato: strength } as const;
      expect.soft(editor.canSetTechnique(attempt)).toBe(false);
      await editor.perform(attempt, active.page.score, () => true);
      expect.soft(state(editor).page === active.page).toBe(true);
      expect(selectedNote(state(editor))).toEqual(tone);
    }
    if (owner === first.note) await editor.perform({ do: "time", by: 1 });
  }
  expect.soft(submit).not.toHaveBeenCalled();
  submit.mockClear();

  await editor.perform({ do: "time", by: -1 });
  const { score } = state(editor).page;
  const plainStaff = score.parts[0]?.staves[0]?.staff;
  if (!plainStaff) throw new Error("Missing the untied guitar.");
  expect(await editor.selectTrack(plainStaff, score)).toBe(true);
  const plain = selectedNote(state(editor));
  if (!plain) throw new Error("Missing the untied tone.");
  expect(plain).not.toHaveProperty("tieEndpoint");
  expect(state(editor).page.score.tieEditingUnavailable).toBe(true);
  for (const strength of ["slight", "wide"] as const) {
    await choose(editor, strength);
    expect(selectedNote(state(editor))).toEqual({ ...plain, vibrato: strength });
  }
  expect(submit.mock.calls.map(([{ action }]) => action)).toEqual(
    ["slight", "wide"].map((vibrato) => ({ do: "edit", edits: [{ do: "setVibrato", note: plain.note, vibrato }] })),
  );
});

test("pending fret input and a retired drawing cancel admission before submission", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await duo(editor);
  const active = state(editor);
  const gesture = vibratoGesture(active, "wide");
  if (!gesture) throw new Error("Missing Wide gesture.");
  await editor.perform(gesture, active.page.score);
  let painted = true;
  const queued = editor.perform(gesture, active.page.score, () => painted);
  painted = false;
  await queued;
  expect(submit).not.toHaveBeenCalled();

  // The target has a pending fret before the older placement can admit the chosen strength.
  const digit = editor.perform({ do: "digit", digit: 1 });
  await editor.perform(gesture, active.page.score, () => true);
  await digit;
  expect(vibratoGesture(state(editor), "wide")).toBeNull();
  expect(state(editor).typed).toBe("1");
  await editor.perform({ do: "cancel" });
  const other = active.page.score.parts[0]?.staves[0]?.staff;
  if (!other) throw new Error("Missing first guitar.");
  expect(await editor.selectTrack(other, state(editor).page.score)).toBe(true);
  await editor.perform(gesture, active.page.score, () => true);
  expect(submit).not.toHaveBeenCalled();
});

test("stale clear names the originating strength and never replays over a refretted tone", async () => {
  const attempts = vi.fn(async (intent: Intent, page: Parameters<RustPort["submit"]>[1]) => {
    const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
    if (edit?.do === "setVibrato" && edit.vibrato === "off") {
      const competing = await rust.submit(
        {
          ...intent,
          operation: operation(),
          action: { do: "edit", edits: [{ do: "changeFret", note: edit.note, stop: { string: 1, fret: 5 } }] },
        },
        page,
      );
      expect(competing.reply.result).toBe("done");
    }
    return rust.submit(intent, page);
  });
  const editor = new Editor({ ...rust, submit: attempts });
  const first = await duo(editor);
  await choose(editor, "wide");
  await choose(editor, "wide");
  expect(state(editor).problem).toMatchObject({
    kind: "refused",
    message: expect.stringContaining("try Wide vibrato again"),
  });
  expect(selectedNote(state(editor))).toMatchObject({ note: first.note, stop: { string: 1, fret: 5 } });
  await editor.perform({ do: "cancel" });
  expect(attempts).toHaveBeenCalledTimes(2);
  expect(currentCell(state(editor))).toMatchObject({
    notes: [{ note: first.note, stop: { string: 1, fret: 5 }, vibrato: "wide" }],
  });
});

test("a reply for an opening that is being replaced cannot reopen an obsolete refusal", async () => {
  const sent = deferred<void>();
  const finish = deferred<void>();
  const editor = new Editor({
    ...rust,
    submit: async (intent, page) => {
      sent.resolve();
      await finish.promise;
      const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
      if (edit?.do !== "setVibrato") throw new Error("Missing vibrato write.");
      const competing = await rust.submit(
        {
          ...intent,
          operation: operation(),
          action: { do: "edit", edits: [{ do: "changeFret", note: edit.note, stop: { string: 1, fret: 5 } }] },
        },
        page,
      );
      expect(competing.reply.result).toBe("done");
      return rust.submit(intent, page);
    },
  });
  await duo(editor);
  const states: (string | undefined)[] = [];
  editor.subscribe(() => states.push(state(editor).problem?.message));
  const pending = choose(editor, "slight");
  await sent.promise;
  const opening = editor.open("piano");
  finish.resolve();
  await Promise.all([pending, opening]);
  expect(state(editor).score).toBe("piano");
  expect(state(editor).problem).toBeNull();
  expect(states.every((message) => message === undefined)).toBe(true);
  expect(selectedNote(state(editor))?.vibrato).toBeUndefined();
});

test("a failed replacement keeps the exact vibrato edit already committed on its live score", async () => {
  const sent = deferred<void>();
  const finish = deferred<void>();
  const editor = new Editor({
    ...rust,
    open: (score, page) => {
      if (score === "piano") throw new CallError("fixture", "The replacement score is unavailable.");
      return rust.open(score, page);
    },
    submit: async (intent, page) => {
      const result = await rust.submit(intent, page);
      expect(result.reply.result).toBe("done");
      sent.resolve();
      await finish.promise;
      return result;
    },
  });
  const first = await duo(editor);
  const pending = choose(editor, "wide");
  await sent.promise;
  const opening = editor.open("piano");
  const refused = expect(opening).rejects.toThrow("The replacement score is unavailable.");
  finish.resolve();
  await Promise.all([pending, refused]);
  expect(state(editor).score).toBe("guitarDuo");
  expect(selectedNote(state(editor))).toEqual({ ...first, vibrato: "wide" });
  await editor.perform({ do: "undo" });
  expect(selectedNote(state(editor))).toEqual(first);
});

test.each(["done", "refused", "lost"] as const)(
  "a submitted vibrato keeps its actual tab until %s is settled",
  async (outcome) => {
    const library = await mkdtemp(join(tmpdir(), "too-loud-vibrato-tabs-"));
    const port = startManagedRust(library);
    const sent = deferred<void>();
    const finish = deferred<void>();
    const late = deferred<Submitted>();
    let committed: Submitted | undefined;
    let pending: Promise<void> | undefined;
    let origin: Editor | undefined;
    try {
      const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
        sent.resolve();
        await finish.promise;
        if (outcome === "lost") {
          committed ??= await port.submit(intent, request);
          return late.promise;
        }
        if (outcome === "done") return port.submit(intent, request);
        return {
          page: await port.read(intent.session, request),
          reply: {
            result: "refused",
            refusal: { reason: "vibratoTie", message: "Remove the tie to set vibrato.", choices: [] },
          },
        };
      });
      const desk = new DocumentDesk({ ...port, submit });
      await desk.open("piano");
      const other = desk.state().active;
      await desk.open("guitarDuo");
      const document = desk.state().active;
      if (!document || !other || document === other) throw new Error("Missing two score tabs.");
      origin = document.editor;
      const tone = await secondGuitar(origin);
      const otherPage = state(other.editor).page;

      // Both switches complete before the queued gesture can submit.
      const queued = choose(origin, "wide");
      expect(desk.select(other.id)).toBe(true);
      expect(desk.select(document.id)).toBe(true);
      await queued;
      expect(submit).not.toHaveBeenCalled();

      if (outcome === "lost") vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
      pending = choose(origin, "wide");
      await sent.promise;
      expect(desk.select(other.id)).toBe(false);
      await desk.requestClose(document.id);
      expect(desk.state().active).toBe(document);
      expect(desk.state().items).toHaveLength(2);
      finish.resolve();
      if (outcome === "lost") await vi.advanceTimersByTimeAsync(3 * PROJECT_REPLY_MS);
      await pending;
      if (outcome === "lost") {
        expect(state(origin).problem?.kind).toBe("lost");
        expect(desk.select(other.id)).toBe(false);
        vi.useRealTimers();
        await origin.perform({ do: "cancel" });
      }
      if (outcome === "refused") expect(state(origin).problem?.kind).toBe("refused");
      expect(desk.state().active).toBe(document);
      expect(selectedNote(state(origin))).toEqual(outcome === "refused" ? tone : { ...tone, vibrato: "wide" });
      const reconciled = state(origin);
      expect(desk.select(other.id)).toBe(true);
      expect(desk.state().active).toBe(other);
      expect(state(other.editor).page).toBe(otherPage);
      const intents = submit.mock.calls.map(([intent]) => intent);
      expect(intents).toEqual(Array(outcome === "lost" ? 3 : 1).fill(intents[0]));
      expect(intents[0]?.session).toBe(document.id);
      if (outcome === "lost") {
        if (!committed) throw new Error("Missing committed vibrato acknowledgement.");
        late.resolve(committed);
        const replies = await Promise.all(submit.mock.results.map(({ value }) => value));
        expect(replies).toEqual(Array(3).fill(committed));
        await setImmediate();
        expect(state(origin)).toBe(reconciled);
        expect(desk.state().active).toBe(other);
        expect(state(other.editor).page).toBe(otherPage);
      }
    } finally {
      finish.resolve();
      if (committed) late.resolve(committed);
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
  },
);
