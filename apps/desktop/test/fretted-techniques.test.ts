import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  currentCell,
  currentStop,
  Editor,
  isPassageTechnique,
  openingPage,
  selectedNote,
  type TechniqueKind,
  techniqueEdit,
  tremoloBarVibratoGesture,
} from "../src/editor/editor.ts";
import type { PassageCommand } from "../src/editor/passage-target.ts";
import { validTransitionProjection } from "../src/editor/transitions.ts";
import { describe } from "../src/editor/words.ts";
import { CallError } from "../src/session/port.ts";
import {
  type Edit,
  type Intent,
  type Page,
  type PageRequest,
  PROJECT_REPLY_MS,
  type SavedVersionCall,
  type Submitted,
} from "../src/session/protocol.ts";
import { checkedSavedVersionReply } from "../src/session/saved-version-reads.ts";
import { DocumentDesk } from "../src/workspace/DocumentDesk.ts";
import { deferred, enterFret, operation, startManagedRust, state } from "./guitar-test.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

const placed = () => true;
const kinds = [
  "naturalHarmonic",
  "artificialHarmonic",
  "ghost",
  "tremoloEighth",
  "tremoloSixteenth",
  "tremoloThirtySecond",
] as const;

function choose(editor: Editor, kind: TechniqueKind, stillPlaced = placed) {
  const before = state(editor);
  const edit = techniqueEdit(before, kind);
  if (!edit) throw new Error(`Missing available ${kind}.`);
  return editor.perform(edit, before.page.score, stillPlaced);
}

function tones(editor: Editor) {
  const cell = currentCell(state(editor));
  if (cell.kind !== "notes") throw new Error("Missing chord.");
  return cell.notes;
}

async function unison(editor: Editor) {
  await enterFret(editor, 7);
  await editor.perform({ do: "line", by: -1 });
  await enterFret(editor, 12);
  await editor.perform({ do: "line", by: 1 });
  expect(tones(editor).map(({ stop, midi }) => [stop?.string, stop?.fret, midi])).toEqual([
    [1, 7, 71],
    [2, 12, 71],
  ]);
  expect(selectedNote(state(editor))?.note).toBe(tones(editor)[0]?.note);
}

test.each(kinds)("%s is one named, reversible edit on the selected unison tone", async (kind) => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  await unison(editor);
  const original = tones(editor);
  const [picked, sibling] = original;
  const harmonic =
    kind === "naturalHarmonic"
      ? { key: 83, touch: 7 }
      : kind === "artificialHarmonic"
        ? { key: 83, touch: 19 }
        : undefined;
  const mark = { ...picked, articulation: kind, ...(harmonic && { harmonic }) };
  const point = currentStop(state(editor));
  submit.mockClear();

  await choose(editor, kind);
  expect(tones(editor)).toEqual([mark, sibling]);
  expect(currentStop(state(editor))).toEqual(point);
  if (harmonic) expect(describe(state(editor))).toContain(`sounds B5, touch fret ${harmonic.touch}`);
  expect(tremoloBarVibratoGesture(state(editor), "slight")).toBeNull();
  for (const other of kinds) {
    if (other !== kind) expect(techniqueEdit(state(editor), other)).toBeNull();
  }
  await editor.perform({ do: "view", view: "staff" });
  expect(selectedNote(state(editor))?.note).toBe(picked?.note);
  await choose(editor, kind);
  expect(tones(editor)).toEqual(original);
  expect(submit.mock.calls.map(([{ action }]) => action)).toEqual(
    [true, false].map((enabled) => ({
      do: "edit",
      edits: [{ do: "setArticulation", articulation: kind, note: picked?.note, enabled }],
    })),
  );
  await editor.perform({ do: "undo" });
  expect(tones(editor)).toEqual([mark, sibling]);
  await editor.perform({ do: "redo" });
  expect(tones(editor)).toEqual(original);
});

test("eligibility uses the actual string, stop, written duration and note-wide conflicts", async () => {
  const editor = new Editor(rust);
  await editor.open("electricGuitar9");
  for (let string = 1; string < 9; string += 1) await editor.perform({ do: "line", by: -1 });
  await enterFret(editor, 6);
  expect(selectedNote(state(editor))?.stop).toEqual({ string: 9, fret: 6 });
  expect(techniqueEdit(state(editor), "naturalHarmonic")).toBeNull();
  await enterFret(editor, 0);
  expect(techniqueEdit(state(editor), "artificialHarmonic")).toBeNull();
  await enterFret(editor, 7);
  await choose(editor, "naturalHarmonic");
  expect(selectedNote(state(editor))).toMatchObject({
    stop: { string: 9, fret: 7 },
    articulation: "naturalHarmonic",
    harmonic: { touch: 7 },
  });
  await choose(editor, "naturalHarmonic");
  await editor.perform({ do: "length", by: -1 });
  expect(currentCell(state(editor)).value.base).toBe("eighth");
  expect(techniqueEdit(state(editor), "tremoloEighth")).toBeNull();
  expect(techniqueEdit(state(editor), "tremoloSixteenth")).not.toBeNull();
  const barMark = tremoloBarVibratoGesture(state(editor), "slight");
  if (!barMark) throw new Error("Missing tremolo-bar gesture on a plain attack.");
  await editor.perform(barMark, state(editor).page.score, placed);
  for (const kind of kinds) expect(techniqueEdit(state(editor), kind)).toBeNull();
});

test("same-mark beats cannot offer or directly submit a local technique as a passage", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  await enterFret(editor, 3);
  await choose(editor, "ghost");
  await editor.perform({ do: "time", by: 1 });
  await enterFret(editor, 5);
  await choose(editor, "ghost");
  await editor.perform({ do: "extendBeats", by: -1 }, state(editor).page.score);
  expect(state(editor).range?.kind).toBe("beats");
  submit.mockClear();
  for (const kind of kinds) {
    expect(techniqueEdit(state(editor), kind)).toBeNull();
    expect(isPassageTechnique(kind)).toBe(false);
    // Simulate an untyped caller bypassing the closed TS command type.
    const unsafe = kind as unknown as PassageCommand;
    expect(editor.canPassage(unsafe)).toBe(false);
    await editor.passage(unsafe);
  }
  expect(submit).not.toHaveBeenCalled();
  expect(editor.canPassage("copy")).toBe(true);
});

function changeChord(page: Page) {
  const changed = structuredClone(page);
  const stop = changed.stops[changed.caret];
  const bar = changed.score.parts
    .flatMap(({ staves }) => staves)
    .find(({ staff }) => staff === changed.staff)
    ?.bars.find(({ measure }) => measure === stop?.measure);
  const attack = bar?.voices.find(({ voice }) => voice === changed.voice)?.cells[stop?.cell ?? -1];
  if (attack?.kind !== "notes") throw new Error("Missing reply chord.");
  return { changed, attack };
}

const malformations = [
  "wrong operation",
  "created note",
  "moved attack",
  "bad harmonic key",
  "changed sibling",
  "marked sibling",
] as const;
test.each(malformations)("rejects a %s in the receipt or chord, then checks the exact real commit", async (fault) => {
  let corrupt = false;
  let admittedPage: Page | undefined;
  const read = vi.fn(async (...args: Parameters<RustPort["read"]>) =>
    corrupt && admittedPage ? admittedPage : rust.read(...args),
  );
  const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>): Promise<Submitted> => {
    const received = await rust.submit(...args);
    const { reply } = received;
    if (!corrupt || reply.result !== "done" || reply.change.kind !== "edited") return received;
    const { changed, attack } = changeChord(received.page);
    switch (fault) {
      case "wrong operation":
        return { ...received, reply: { ...reply, operation: operation() } };
      case "created note":
        return { ...received, reply: { ...reply, change: { ...reply.change, notes: [attack.notes[0]?.note ?? ""] } } };
      case "moved attack":
        Object.assign(attack, { onset: "1/2" });
        break;
      case "bad harmonic key":
        Object.assign(attack.notes[0] ?? {}, { harmonic: { key: 71, touch: 7 } });
        break;
      case "changed sibling":
        Object.assign(attack.notes[1] ?? {}, { articulation: "ghost" });
        break;
      case "marked sibling":
        Reflect.deleteProperty(attack.notes[0] ?? {}, "articulation");
        Reflect.deleteProperty(attack.notes[0] ?? {}, "harmonic");
        Object.assign(attack.notes[1] ?? {}, { articulation: "naturalHarmonic", harmonic: { key: 71, touch: 12 } });
        break;
    }
    return { ...received, page: changed };
  });
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitar");
  await unison(editor);
  admittedPage = state(editor).page;
  const original = tones(editor);
  submit.mockClear();
  corrupt = true;
  await choose(editor, "naturalHarmonic");
  expect(state(editor).page).toBe(admittedPage);
  expect(state(editor).problem?.message).toContain("result is unknown");
  expect(tones(editor)).toEqual(original);
  expect(editor.documentCloseBlock()).toContain("result is unknown");
  await editor.perform({ do: "undo" });
  expect(submit).toHaveBeenCalledTimes(1);

  corrupt = false;
  await editor.perform({ do: "confirm" });
  expect(read).toHaveBeenCalledTimes(2);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(tones(editor)).toEqual([
    { ...original[0], articulation: "naturalHarmonic", harmonic: { key: 83, touch: 7 } },
    original[1],
  ]);
});

function ghostEdit(intent: Intent) {
  const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
  return edit?.do === "setArticulation" && edit.articulation === "ghost" ? edit : null;
}

interface TechniquePair {
  readonly sourceBar: number;
  readonly destinationBar: number;
  readonly endpoint: "source" | "destination";
  readonly sibling?: true;
}

async function openTechniquePair(request: PageRequest, pair: TechniquePair): Promise<Page> {
  const { sourceBar, destinationBar, endpoint, sibling } = pair;
  const blank = await rust.open(sourceBar === 16 ? "guitarDuo" : "guitar", {
    ...request,
    first: sourceBar === 16 ? 5 : 1,
  });
  const source = blank.score.measures.find(({ number }) => number === sourceBar);
  const destination = blank.score.measures.find(({ number }) => number === destinationBar);
  if (!source || !destination) throw new Error("Missing the test measures.");
  const { staff, voice } = blank;
  const sameBar = sourceBar === destinationBar;
  const from = { staff, voice, measure: source.measure, onset: sameBar ? "0" : "3" };
  const to = { staff, voice, measure: destination.measure, onset: sameBar ? "1" : "0" };
  const { measure, onset } = endpoint === "source" ? from : to;
  const write = async (before: Page, edits: readonly Edit[]) => {
    const written = await rust.submit(
      {
        session: before.score.session,
        expected: before.score.revision,
        operation: operation(),
        action: { do: "edit", edits },
      },
      { ...request, staff, voice, caret: { measure, onset } },
    );
    expect(written.reply.result).toBe("done");
    return written.page;
  };
  const pairPage = await write(
    blank,
    (
      [
        [from, 7],
        [to, 9],
      ] as const
    ).map(([at, fret]) => ({
      do: "insertFret",
      at,
      value: request.step,
      stop: { string: 1, fret },
    })),
  );
  return sibling
    ? write(pairPage, [
        { do: "addFret", event: attackAt(pairPage, sourceBar, from.onset).event, stop: { string: 2, fret: 5 } },
        { do: "addFret", event: attackAt(pairPage, destinationBar, to.onset).event, stop: { string: 2, fret: 7 } },
      ])
    : pairPage;
}

function attackAt(page: Page, number: number, onset: string) {
  const head = page.score.measures.find((bar) => bar.number === number);
  const staff = page.score.parts.flatMap(({ staves }) => staves).find((staff) => staff.staff === page.staff);
  const attack = staff?.bars
    .find(({ measure }) => measure === head?.measure)
    ?.voices.find(({ voice }) => voice === page.voice)
    ?.cells.find((cell) => cell.onset === onset);
  if (attack?.kind !== "notes") throw new Error(`Missing notes in measure ${number} on ${onset}.`);
  return attack;
}

function noteAt(page: Page, number: number, onset: string, string: number) {
  const note = attackAt(page, number, onset).notes.find(({ stop }) => stop?.string === string);
  if (!note) throw new Error(`Missing tone at ${number}:${onset} on string ${string}.`);
  return note;
}

const techniquePairs = [
  { title: "same bar", sourceBar: 1, destinationBar: 1, endpoint: "source" },
  { title: "cross-bar source", sourceBar: 1, destinationBar: 2, endpoint: "source" },
  { title: "cross-bar destination", sourceBar: 1, destinationBar: 2, endpoint: "destination" },
  { title: "clipped cross-bar source", sourceBar: 16, destinationBar: 17, endpoint: "source" },
  { title: "crossing with an independent sibling", sourceBar: 1, destinationBar: 2, endpoint: "source", sibling: true },
] as const satisfies readonly (TechniquePair & { title: string })[];

test.each(techniquePairs)("sets, clears and restores Ghost on $title in one edit at a time", async (pair) => {
  const submit = vi.fn(rust.submit);
  const read = vi.fn(rust.read);
  const fixture = await openTechniquePair(openingPage(), pair);
  const editor = new Editor({ ...rust, submit, read, open: async () => fixture });
  await editor.open(pair.sourceBar === 16 ? "guitarDuo" : "guitar");
  const { sourceBar, destinationBar, endpoint } = pair;
  const sibling = "sibling" in pair;
  const crossBar = sourceBar !== destinationBar;
  const clipped = sourceBar === 16;
  const from = crossBar ? "3" : "0";
  const to = crossBar ? "0" : "1";
  const sourceTone = (page: Page) => noteAt(page, sourceBar, from, 1);
  const notes = (page: Page) => {
    const attacks = [attackAt(page, sourceBar, from)];
    if (!clipped) attacks.push(attackAt(page, destinationBar, to));
    return attacks.map(({ event, onset, value, notes }) => ({
      event,
      onset,
      value,
      notes: notes.map(({ note, stop, written, sounding, midi }) => ({ note, stop, written, sounding, midi })),
    }));
  };
  const before = state(editor);
  const initialOffer = sourceTone(before.page).transitionCandidate;
  expect(initialOffer).toMatchObject({ ascending: true, ...(clipped && { clipped: true }) });
  if (!clipped) expect(initialOffer?.note).toBe(noteAt(before.page, destinationBar, to, 1).note);
  else expect(before.page.score.measures.at(-1)?.number).toBe(sourceBar);
  const siblingOffer = sibling ? noteAt(before.page, sourceBar, from, 2).transitionCandidate : undefined;
  if (sibling) expect(siblingOffer?.note).toBe(noteAt(before.page, destinationBar, to, 2).note);
  const id = endpoint === "source" ? sourceTone(before.page).note : noteAt(before.page, destinationBar, to, 1).note;
  expect(before.selected).toBe(id);
  expect(editor.checkingTechniqueFrom(before)).toBe(false);
  const initialNotes = notes(before.page);
  const assertProjection = (marked: boolean, revisions: number) => {
    const live = state(editor);
    expect(live.page.score.revision).toBe(String(BigInt(before.page.score.revision) + BigInt(revisions)));
    expect(notes(live.page)).toEqual(initialNotes);
    expect(selectedNote(live)).toMatchObject({ note: id });
    expect(selectedNote(live)?.articulation).toBe(marked ? "ghost" : undefined);
    expect(sourceTone(live.page).transitionCandidate).toEqual(marked ? undefined : initialOffer);
    expect(live.page.score.measures.find(({ number }) => number === sourceBar)?.actualLength).toBe(
      crossBar && (!marked || sibling) ? "4" : undefined,
    );
    if (sibling) expect(noteAt(live.page, sourceBar, from, 2).transitionCandidate).toEqual(siblingOffer);
    expect(editor.documentCloseBlock()).toBeNull();
    expect(live.problem).toBeNull();
  };
  assertProjection(false, 0);

  await choose(editor, "ghost");
  expect(read).toHaveBeenCalledTimes(1);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(state(editor).page.lastOperation).toBe(submit.mock.lastCall?.[0].operation);
  assertProjection(true, 1);
  await editor.perform({ do: "undo" });
  assertProjection(false, 2);
  await editor.perform({ do: "redo" });
  assertProjection(true, 3);

  read.mockClear();
  submit.mockClear();
  await choose(editor, "ghost");
  expect(read).toHaveBeenCalledTimes(1);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(state(editor).page.lastOperation).toBe(submit.mock.lastCall?.[0].operation);
  expect(submit.mock.lastCall?.[0].action).toEqual({
    do: "edit",
    edits: [{ do: "setArticulation", note: id, articulation: "ghost", enabled: false }],
  });
  expect(editor.checkingTechniqueFrom(before)).toBe(false);
  assertProjection(false, 4);
  await editor.perform({ do: "undo" });
  assertProjection(true, 5);
  await editor.perform({ do: "redo" });
  assertProjection(false, 6);
});

test.each(["unrelated length", "wrong retained length", "changed section", "wrong authority"] as const)(
  "keeps protection through a %s in both the reply and the checked read",
  async (fault) => {
    const pair = { sourceBar: 1, destinationBar: 2, endpoint: "source", sibling: true } as const;
    let corrupt = false;
    function projected(page: Page): Page {
      if (!corrupt) return page;
      const copy = structuredClone(page);
      const [source, , unrelated] = copy.score.measures;
      if (!source || !unrelated) throw new Error("Missing head for changed reply.");
      switch (fault) {
        case "unrelated length":
          Object.assign(unrelated, { actualLength: "4" });
          break;
        case "wrong retained length":
          Object.assign(source, { actualLength: "9/2" });
          Object.assign(attackAt(copy, 1, "3").value, { dots: 1 });
          break;
        case "changed section":
          Object.assign(unrelated, { section: "Changed section" });
          break;
        case "wrong authority":
          Object.assign(copy.score, { session: "unrelated-session" });
          break;
      }
      expect(validTransitionProjection(copy)).toBe(true);
      return copy;
    }
    const submit = vi.fn(async (intent: Intent, request: PageRequest) => {
      const response = await rust.submit(intent, request);
      return { ...response, page: projected(response.page) };
    });
    const read = vi.fn(async (session: string, request: PageRequest) => projected(await rust.read(session, request)));
    const fixture = await openTechniquePair(openingPage(), pair);
    const editor = new Editor({ ...rust, submit, read, open: async () => fixture });
    await editor.open("guitar");
    // On clear the source is allowed to regain length evidence. The unrelated head must stay unchanged.
    const clearing = fault === "unrelated length";
    if (clearing) await choose(editor, "ghost");
    const before = state(editor);
    expect(editor.checkingTechniqueFrom(before)).toBe(false);
    expect(before.page.score.measures[0]?.actualLength).toBe("4");
    submit.mockClear();
    read.mockClear();
    corrupt = true;
    await choose(editor, "ghost");
    expect(state(editor).page).toBe(before.page);
    expect(editor.checkingTechniqueFrom(before)).toBe(true);
    expect(editor.checkingTechniqueFrom({ ...before })).toBe(false);
    expect(state(editor).problem?.message).toContain("result is unknown");
    expect(editor.documentCloseBlock()).toContain("result is unknown");
    await editor.perform({ do: "undo" });
    await editor.perform({ do: "confirm" });
    expect(state(editor).page).toBe(before.page);
    expect(submit).toHaveBeenCalledTimes(1);
    expect(read).toHaveBeenCalledTimes(2);
    corrupt = false;
    await editor.perform({ do: "cancel" });
    expect(submit).toHaveBeenCalledTimes(1);
    expect(read).toHaveBeenCalledTimes(3);
    expect(state(editor).page.score.revision).toBe(String(BigInt(before.page.score.revision) + 1n));
    expect(state(editor).page.lastOperation).toBe(submit.mock.lastCall?.[0].operation);
    expect(selectedNote(state(editor))?.articulation).toBe(clearing ? undefined : "ghost");
    expect(editor.checkingTechniqueFrom(before)).toBe(false);
    expect(editor.documentCloseBlock()).toBeNull();
  },
);

/** At fret 3 the real Host refuses this touch without advancing the score or its history. */
async function naturalRefusal(intent: Intent, request: PageRequest) {
  const ghost = ghostEdit(intent);
  if (!ghost) throw new Error("Missing Ghost request.");
  const response = await rust.submit(
    {
      ...intent,
      operation: operation(),
      action: { do: "edit", edits: [{ ...ghost, articulation: "naturalHarmonic" }] },
    },
    request,
  );
  if (response.reply.result !== "refused" || response.page.score.revision !== intent.expected) {
    throw new Error("Expected an unchanged refusal at fret 3.");
  }
  return { ...response, reply: response.reply };
}

test.each(["available", "unavailable", "stale"] as const)(
  "an unchanged Host refusal settles only after an authoritative read (%s first read)",
  async (firstRead) => {
    const captured = deferred<void>();
    const send = deferred<void>();
    let response: Awaited<ReturnType<typeof naturalRefusal>> | undefined;
    let recovery = firstRead;
    const read = vi.fn(async (...args: Parameters<RustPort["read"]>) => {
      const page = await rust.read(...args);
      captured.resolve();
      await send.promise;
      if (recovery === "unavailable") throw new Error("Read did not come.");
      return recovery === "stale" ? { ...page, score: { ...page.score, revision: "0" } } : page;
    });
    const submit = vi.fn(async (intent: Intent, request: PageRequest) => {
      if (!ghostEdit(intent)) return rust.submit(intent, request);
      response = await naturalRefusal(intent, request);
      return response;
    });
    const editor = new Editor({ ...rust, submit, read });
    await editor.open("guitar");
    await enterFret(editor, 3);
    const before = state(editor).page;
    submit.mockClear();
    const applying = choose(editor, "ghost");
    try {
      await captured.promise;
      expect(editor.documentCloseBlock()).toContain("current technique edit");
      expect(state(editor).problem).toBeNull();
      send.resolve();
      await applying;
      if (firstRead !== "available") {
        expect(state(editor).page).toBe(before);
        expect(state(editor).problem?.message).toContain("result is unknown");
        expect(editor.documentCloseBlock()).toContain("result is unknown");
        await editor.perform({ do: "undo" });
        expect(submit).toHaveBeenCalledTimes(1);
        recovery = "available";
        await editor.perform({ do: "cancel" });
      }
      expect(read).toHaveBeenCalledTimes(firstRead === "available" ? 1 : 2);
      expect(submit).toHaveBeenCalledTimes(1);
      expect(state(editor).page).toBe(before);
      expect(state(editor).problem?.message).toBe(response?.reply.refusal.message);
      expect(editor.documentCloseBlock()).toBeNull();
      expect(selectedNote(state(editor))?.articulation).toBeUndefined();
    } finally {
      send.resolve();
      await applying;
    }
  },
);

test.each(["committed", "undone"] as const)(
  "a crossed refusal yields to the authoritative %s technique",
  async (outcome) => {
    const read = vi.fn(rust.read);
    const submit = vi.fn(async (intent: Intent, request: PageRequest) => {
      if (!ghostEdit(intent)) return rust.submit(intent, request);
      const refusal = await naturalRefusal(intent, request);
      const accepted = await rust.submit(intent, request);
      expect(accepted.reply.result).toBe("done");
      if (outcome === "undone") {
        const undo = await rust.submit(
          { ...intent, expected: accepted.page.score.revision, operation: operation(), action: { do: "undo" } },
          request,
        );
        expect(undo.reply.result).toBe("done");
      }
      return refusal;
    });
    const editor = new Editor({ ...rust, submit, read });
    await editor.open("guitar");
    await enterFret(editor, 3);
    const before = state(editor).page;
    submit.mockClear();
    await choose(editor, "ghost");
    expect(read).toHaveBeenCalledTimes(1);
    expect(submit).toHaveBeenCalledTimes(1);
    expect(editor.documentCloseBlock()).toBeNull();
    if (outcome === "committed") {
      expect(state(editor).page.score.revision).toBe(String(BigInt(before.score.revision) + 1n));
      expect(selectedNote(state(editor))?.articulation).toBe("ghost");
      expect(state(editor).problem).toBeNull();
    } else {
      expect(state(editor).page.score.revision).toBe(String(BigInt(before.score.revision) + 2n));
      expect(selectedNote(state(editor))?.articulation).toBeUndefined();
      expect(state(editor).problem?.message).toContain("score changed");
    }
  },
);

test("a refusal cannot settle from an unchanged read captured while the initial delivery was outstanding", async () => {
  const started = deferred<void>();
  const sendOriginal = deferred<void>();
  const originalResult = deferred<Submitted>();
  const captured = deferred<Page>();
  const releaseRead = deferred<void>();
  const attempts: [Intent, PageRequest][] = [];
  let readCount = 0;
  const submit = vi.fn(async (intent: Intent, request: PageRequest) => {
    if (!ghostEdit(intent)) return rust.submit(intent, request);
    attempts.push([intent, request]);
    if (attempts.length > 1) return naturalRefusal(intent, request);
    started.resolve();
    await sendOriginal.promise;
    const accepted = await rust.submit(intent, request);
    originalResult.resolve(accepted);
    return accepted;
  });
  const read = vi.fn(async (...args: Parameters<RustPort["read"]>) => {
    readCount += 1;
    const hold = readCount === 3;
    const page = await rust.read(...args);
    if (hold) {
      captured.resolve(page);
      await releaseRead.promise;
    }
    return page;
  });
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitar");
  await enterFret(editor, 3);
  const before = state(editor).page;
  submit.mockClear();
  vi.useFakeTimers();
  const applying = choose(editor, "ghost");
  let checking: Promise<void> | undefined;
  try {
    await started.promise;
    await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS + 1);
    await applying;
    expect(state(editor).problem?.message).toContain("result is unknown");
    expect(read).toHaveBeenCalledTimes(1);
    expect(attempts).toHaveLength(1);

    checking = editor.perform({ do: "confirm" });
    const older = await captured.promise;
    expect(older.score.revision).toBe(before.score.revision);
    expect(attempts).toHaveLength(2);
    expect(attempts[1]?.[0]).toBe(attempts[0]?.[0]);
    expect(attempts[1]?.[1]).toBe(attempts[0]?.[1]);
    sendOriginal.resolve();
    const accepted = await originalResult.promise;
    expect(accepted.reply.result).toBe("done");
    // Let the delivery's finally finish before returning the previously captured page.
    await vi.advanceTimersByTimeAsync(0);
    releaseRead.resolve();
    await checking;
    expect(state(editor).page).toBe(before);
    expect(state(editor).problem?.message).toContain("result is unknown");
    expect(editor.documentCloseBlock()).toContain("result is unknown");
    expect(editor.documentSwitchBlock()).toContain("result is unknown");
    await editor.perform({ do: "undo" });
    expect(submit).toHaveBeenCalledTimes(2);

    await editor.perform({ do: "cancel" });
    expect(read).toHaveBeenCalledTimes(4);
    expect(submit).toHaveBeenCalledTimes(2);
    expect(state(editor).page.score.revision).toBe(String(BigInt(before.score.revision) + 1n));
    expect(state(editor).page.lastOperation).toBe(attempts[0]?.[0].operation);
    expect(selectedNote(state(editor))?.articulation).toBe("ghost");
    expect(editor.documentCloseBlock()).toBeNull();
    await editor.perform({ do: "undo" });
    expect(state(editor).page.score.revision).toBe(String(BigInt(before.score.revision) + 2n));
    expect(selectedNote(state(editor))?.articulation).toBeUndefined();
    await editor.perform({ do: "redo" });
    expect(state(editor).page.score.revision).toBe(String(BigInt(before.score.revision) + 3n));
    expect(selectedNote(state(editor))?.articulation).toBe("ghost");
  } finally {
    sendOriginal.resolve();
    releaseRead.resolve();
    vi.useRealTimers();
    await Promise.all([applying, checking]);
  }
});

test("Escape only reads, Enter replays the same operation after an unchanged read", async () => {
  const attempts: Intent[] = [];
  const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
    const [intent] = args;
    if (intent.action.do === "edit" && intent.action.edits[0]?.do === "setArticulation") {
      attempts.push(intent);
      if (attempts.length === 1) throw new Error("Delivery was interrupted.");
    }
    return rust.submit(...args);
  });
  const read = vi.fn(rust.read);
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitar");
  await enterFret(editor, 3);
  await choose(editor, "ghost");
  expect(attempts).toHaveLength(1);
  await editor.perform({ do: "cancel" });
  expect(read).toHaveBeenCalledTimes(2);
  expect(attempts).toHaveLength(1);
  await editor.perform({ do: "confirm" });
  expect(read).toHaveBeenCalledTimes(4);
  expect(attempts).toHaveLength(2);
  expect(attempts[1]).toBe(attempts[0]);
  expect(selectedNote(state(editor))?.articulation).toBe("ghost");
});

test("an older read cannot erase a checked receipt or authorize another delivery", async () => {
  let older: Page | undefined;
  const read = vi.fn(async (...args: Parameters<RustPort["read"]>) => older ?? rust.read(...args));
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitar");
  await enterFret(editor, 3);
  older = state(editor).page;
  submit.mockClear();
  await choose(editor, "artificialHarmonic");
  expect(state(editor).page).toBe(older);
  expect(state(editor).problem?.message).toContain("unknown");
  await editor.perform({ do: "confirm" });
  expect(state(editor).page).toBe(older);
  expect(read).toHaveBeenCalledTimes(2);
  expect(submit).toHaveBeenCalledTimes(1);
  older = undefined;
  await editor.perform({ do: "cancel" });
  expect(selectedNote(state(editor))?.harmonic).toEqual({ key: 79, touch: 15 });
  expect(submit).toHaveBeenCalledTimes(1);
});

test.each(["original", "replayed"] as const)("a held %s receipt cannot overwrite a later Undo", async (receipt) => {
  const held = deferred<void>();
  const submitted = deferred<Submitted>();
  const read = vi.fn(rust.read);
  const submit = vi.fn(async (...args: Parameters<RustPort["submit"]>) => {
    const [intent, request] = args;
    const accepted = await rust.submit(...args);
    if (intent.action.do === "edit" && intent.action.edits[0]?.do === "setArticulation") {
      submitted.resolve(accepted);
      await held.promise;
      return receipt === "original" ? accepted : rust.submit(intent, request);
    }
    return accepted;
  });
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitar");
  await unison(editor);
  const before = state(editor);
  submit.mockClear();
  const applying = choose(editor, "naturalHarmonic");
  try {
    const accepted = await submitted.promise;
    expect(accepted.reply.result).toBe("done");
    const caret = currentStop(before);
    const undone = await rust.submit(
      {
        session: accepted.page.score.session,
        expected: accepted.page.score.revision,
        operation: operation(),
        action: { do: "undo" },
      },
      {
        ...openingPage(),
        staff: before.page.staff,
        voice: before.page.voice,
        caret: { measure: caret.measure, onset: caret.onset },
      },
    );
    expect(undone.reply.result).toBe("done");
    void choose(editor, "naturalHarmonic");
    expect(submit).toHaveBeenCalledTimes(1);
    expect(editor.documentSwitchBlock()).toContain("current technique edit");
    expect(state(editor).page).toBe(before.page);
    held.resolve();
    await applying;
    expect(read).toHaveBeenCalledTimes(1);
    expect(state(editor).page.score.revision).toBe(undone.page.score.revision);
    expect(state(editor).page.lastOperation).toBe(undone.page.lastOperation);
    expect(selectedNote(state(editor))?.articulation).toBeUndefined();
    expect(state(editor).problem?.message).toContain("score changed");
    await editor.perform({ do: "redo" });
    expect(selectedNote(state(editor))?.harmonic).toEqual({ key: 83, touch: 7 });
  } finally {
    held.resolve();
    await applying;
  }
});

test("retired paint and an away-and-back tab activation cannot dispatch a queued local mark", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-technique-tabs-"));
  const port = startManagedRust(library);
  try {
    const submit = vi.fn(port.submit);
    const desk = new DocumentDesk({ ...port, submit });
    await desk.open("piano");
    const other = desk.state().active;
    await desk.open("guitar");
    const document = desk.state().active;
    if (!other || !document || other === document) throw new Error("Missing separate score tabs.");
    const editor = document.editor;
    await enterFret(editor, 7);
    submit.mockClear();
    let visible = true;
    const stale = choose(editor, "naturalHarmonic", () => visible);
    visible = false;
    await stale;

    const queued = choose(editor, "naturalHarmonic");
    expect(desk.select(other.id)).toBe(true);
    expect(desk.select(document.id)).toBe(true);
    await queued;
    expect(submit).not.toHaveBeenCalled();
    await choose(editor, "naturalHarmonic");
    expect(submit).toHaveBeenCalledTimes(1);
    expect(selectedNote(state(editor))?.harmonic).toEqual({ key: 83, touch: 7 });
  } finally {
    port.end();
    await port.exited;
    await rm(library, { recursive: true, force: true });
  }
});

test("real Save comparison carries only the changed note and rejects contradictory historical facts", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-technique-versions-"));
  const port = startManagedRust(library);
  try {
    const editor = new Editor(port);
    await editor.open("guitar");
    await unison(editor);
    expect(await editor.saveDocument()).toBe(true);
    await choose(editor, "naturalHarmonic");
    expect(await editor.saveDocument()).toBe(true);
    const { session, revision } = state(editor).page.score;
    const history = await port.project({ session, revision, action: "listVersions" });
    if (history.kind !== "versions" || !history.head || !history.versions[0]) throw new Error("Missing Saves.");
    const call = {
      session,
      revision,
      action: "compareVersions",
      before: history.versions[0],
      after: history.head,
      head: history.head,
    } satisfies SavedVersionCall;
    const reply = await port.project(call);
    if (reply.kind !== "versionComparison") throw new Error("Missing Save comparison.");
    expect(checkedSavedVersionReply(call, reply)).toBe(reply);
    expect(reply.notes.changed).toBe(1);
    const row = reply.notes.sample[0];
    if (!row?.after || !row.before) throw new Error("Missing changed note.");
    expect(row.before.articulation).toBeUndefined();
    expect(row.after).toEqual({ ...row.before, articulation: "naturalHarmonic", harmonic: { key: 83, touch: 7 } });
    for (const patch of [
      { articulation: "accent" },
      { articulation: "ghost" },
      { articulation: "tremoloEighth", harmonic: undefined, value: { base: "eighth", dots: 0, tuplet: null } },
      { harmonic: undefined },
      { harmonic: { key: 128, touch: 7 } },
      { harmonic: { key: 83, touch: 256 } },
      { harmonic: { key: 83, touch: 12 } },
      { harmonic: { key: 71, touch: 7 } },
      { harmonic: { key: 83, touch: 7, stop: 7 } },
    ]) {
      const after = { ...row.after, ...patch };
      if (patch.harmonic === undefined && "harmonic" in patch) delete after.harmonic;
      expect(
        checkedSavedVersionReply(call, { ...reply, notes: { ...reply.notes, sample: [{ ...row, after }] } }),
      ).toBeNull();
    }
  } finally {
    port.end();
    await port.exited;
    await rm(library, { recursive: true, force: true });
  }
});

test.each(["ghost", "naturalHarmonic", "tremoloEighth"] as const)(
  "a definite storage refusal releases the %s action without a second write",
  async (kind) => {
    let fail = false;
    const submit = vi.fn((intent: Intent, request: PageRequest) => {
      if (fail)
        return Promise.reject(new CallError("projectStorageFailed", "Injected failed read before publication."));
      return rust.submit(intent, request);
    });
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitar");
    await unison(editor);
    const before = state(editor).page;
    fail = true;
    submit.mockClear();
    await choose(editor, kind);
    expect(submit).toHaveBeenCalledTimes(1);
    expect(state(editor).problem).toEqual({ kind: "refused", message: "Injected failed read before publication." });
    expect(state(editor).page).toBe(before);
    expect(editor.documentCloseBlock()).toBeNull();
  },
);

test("a late Ghost custody error overrides an unchanged recovery page", async () => {
  const submission = deferred<Submitted>();
  const sending = deferred<void>();
  const checking = deferred<void>();
  const readResult = deferred<Page>();
  let fault = false;
  const library = await mkdtemp(join(tmpdir(), "too-loud-ghost-custody-"));
  const writer = startManagedRust(library);
  const desk = new DocumentDesk({
    ...writer,
    submit: (intent, request) => {
      if (!fault) return writer.submit(intent, request);
      sending.resolve();
      return submission.promise;
    },
    read: (session, request) => {
      if (!fault) return writer.read(session, request);
      checking.resolve();
      return readResult.promise;
    },
  });
  try {
    await desk.start();
    const document = desk.state().active;
    if (!document) throw new Error("Missing scratch tab.");
    const { editor, id } = document;
    await unison(editor);
    await desk.save(id);
    const original = state(editor).page;
    expect(original.project).toMatchObject({ id: "1", dirty: false });
    fault = true;
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const editing = choose(editor, "ghost");
    await sending.promise;
    await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS);
    await checking.promise;
    submission.reject(new CallError("projectUncertain", "The library lost write custody."));
    await vi.advanceTimersByTimeAsync(0);
    readResult.resolve(original);
    await editing;
    await editor.idle();
    expect(editor.project()).toMatchObject({ status: "uncertain", error: "The library lost write custody." });
    expect(state(editor).page).toBe(original);
    await desk.requestClose(id);
    expect(desk.state().prompt).toMatchObject({ id, uncertain: true });
  } finally {
    vi.useRealTimers();
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true, force: true });
  }
});

test("Ghost waits for an older delivery after a definite replay rejection", async () => {
  const first = deferred<Submitted>();
  const sent: [Intent, PageRequest][] = [];
  let editing = false;
  const editor = new Editor({
    ...rust,
    submit: async (intent, request) => {
      if (!editing) return rust.submit(intent, request);
      sent.push([intent, request]);
      if (sent.length === 1) return first.promise;
      throw new CallError("projectStorageFailed", "This replay was refused before storage.");
    },
  });
  await editor.open("guitar");
  await unison(editor);
  const original = state(editor).page;
  editing = true;
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const applying = choose(editor, "ghost");
    await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS);
    await applying;
    expect(editor.documentCloseBlock()).toMatch(/unknown/iu);
    await editor.perform({ do: "confirm" });
    expect(sent[1]).toEqual(sent[0]);
    expect(editor.documentCloseBlock()).toMatch(/unknown/iu);
    const originalCall = sent[0];
    if (!originalCall) throw new Error("Missing Ghost request.");
    first.resolve(await rust.submit(...originalCall));
    await editor.perform({ do: "cancel" });
    expect(selectedNote(state(editor))?.articulation).toBe("ghost");
    expect(state(editor).page.score.revision).toBe(String(BigInt(original.score.revision) + 1n));
    expect(editor.documentCloseBlock()).toBeNull();
  } finally {
    first.reject(new Error("Fixture delivery retired."));
    vi.useRealTimers();
  }
});

test.each([
  ["undo", "original"],
  ["undo", "retry"],
  ["ghost", "original"],
  ["ghost", "retry"],
] as const)("late custody of the %s %s winner's duplicate reaches its inactive owner", async (kind, winner) => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-late-custody-"));
  const writer = startManagedRust(library);
  const responses = [deferred<Submitted>(), deferred<Submitted>()];
  const retryStarted = deferred<void>();
  const calls: [Intent, PageRequest][] = [];
  let capturing = false;
  const desk = new DocumentDesk({
    ...writer,
    submit: (intent, request) => {
      if (!capturing) return writer.submit(intent, request);
      calls.push([intent, request]);
      if (calls.length === 2) retryStarted.resolve();
      const response = responses[calls.length - 1];
      if (!response) throw new Error("Unexpected new submission.");
      return response.promise;
    },
  });
  try {
    await desk.start();
    const owner = desk.state().active;
    if (!owner) throw new Error("Missing original score.");
    const { editor, id } = owner;
    await enterFret(editor, 3);
    await desk.save(id);
    const original = state(editor).page;
    expect(original.project).toMatchObject({ id: "1", dirty: false });
    capturing = true;
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const first = kind === "ghost" ? choose(editor, "ghost") : editor.perform({ do: "undo" });
    await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS);
    if (kind === "ghost") {
      await first;
      void editor.perform({ do: "confirm" });
    }
    await retryStarted.promise;
    const call = calls[0];
    if (!call) throw new Error("Missing original request.");
    expect(calls[1]).toEqual(call);
    const accepted = await writer.submit(...call);
    const winning = winner === "original" ? 0 : 1;
    responses[winning]?.resolve(accepted);
    await vi.advanceTimersByTimeAsync(0);
    if (kind === "ghost" && winning === 0) {
      // The first wait expired. Its real commit can still be checked in Rust
      // while the matching retry remains unsettled.
      await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS);
      await editor.idle();
      await editor.perform({ do: "cancel" });
    } else {
      await editor.idle();
    }
    expect(state(editor).page.score.revision).toBe(String(BigInt(original.score.revision) + 1n));
    expect(editor.project().status).toBe("ready");
    expect(editor.documentCloseBlock()).toBeNull();
    const visible = state(editor).page;
    capturing = false;
    await desk.open("piano");
    const other = desk.state().active;
    if (!other || other.id === id) throw new Error("Missing independent active score.");
    const independent = state(other.editor).page;
    const custody = new CallError("projectUncertain", "The accepted edit lost project write custody.");
    responses[1 - winning]?.reject(custody);
    await vi.advanceTimersByTimeAsync(0);
    await editor.idle();
    expect(editor.project()).toMatchObject({ status: "uncertain", error: custody.message });
    expect(state(editor).page).toBe(visible);
    expect(other.editor.project().status).toBe("ready");
    expect(state(other.editor).page).toBe(independent);
    expect(calls).toHaveLength(2);
    await desk.requestClose(id);
    expect(desk.state().prompt).toMatchObject({ id, uncertain: true });
  } finally {
    for (const response of responses) response.reject(new Error("Fixture delivery retired."));
    vi.useRealTimers();
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true, force: true });
  }
});

test.each([
  "replacement",
  "replacement after closure",
  "checked close",
  "other question",
  "unavailable",
  "closedSession",
  "closed delivery first",
] as const)("a settled Undo keeps the unrelated %s case fenced from its remaining delivery", async (ending) => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-custody-boundary-"));
  const writer = startManagedRust(library);
  const original = deferred<Submitted>();
  const retired = deferred<Submitted>();
  let fault = false;
  let undoCount = 0;
  let unrelated = false;
  const replace = ending === "replacement" || ending === "replacement after closure";
  const twoHeld = ending === "closed delivery first" || ending === "replacement after closure";
  const port = {
    ...writer,
    submit: (intent: Intent, request: PageRequest) => {
      if (unrelated) return Promise.reject(new Error("The separate edit had no reply."));
      if (fault && intent.action.do === "undo") {
        undoCount += 1;
        if (undoCount === 1) return original.promise;
        if (undoCount === 2 && twoHeld) return retired.promise;
      }
      return writer.submit(intent, request);
    },
  };
  const desk = replace ? undefined : new DocumentDesk(port);
  try {
    await desk?.start();
    const document = desk?.state().active;
    const editor = document?.editor ?? new Editor(port);
    if (!document) await editor.open("guitar");
    await enterFret(editor, 3);
    await editor.saveDocument();
    const owner = state(editor).page;
    expect(owner.project).toMatchObject({ id: "1", dirty: false });
    fault = true;
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const undo = editor.perform({ do: "undo" });
    const duplicates = twoHeld ? 2 : 1;
    await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS * duplicates);
    await undo;
    expect(undoCount).toBe(duplicates + 1);
    expect(state(editor).page.canRedo).toBe(true);
    const oldSession = state(editor).page.score.session;

    if (replace) {
      await editor.saveDocument();
      await editor.open("piano");
      expect(state(editor).page.score.session).not.toBe(oldSession);
    } else if (ending === "checked close") {
      if (!desk || !document) throw new Error("Missing mounted editor.");
      await desk.requestClose(document.id);
      expect(desk.state().prompt).toMatchObject({ id: document.id, uncertain: false });
      await desk.decideClose("discard");
      expect(desk.state().items.map(({ id }) => id)).not.toContain(document.id);
      const replacement = desk.state().active?.editor;
      if (!replacement) throw new Error("Missing new scratch editor.");
      await replacement.openProject("1");
      const reopened = desk.state().active?.editor;
      if (!reopened) throw new Error("Missing reopened project.");
      expect(state(reopened).page.score.session).not.toBe(oldSession);
    } else if (ending === "other question") {
      unrelated = true;
      await editor.perform({ do: "digit", digit: 8 });
      expect(state(editor).problem?.kind).toBe("lost");
    }

    const visible = editor.state()?.page;
    if (twoHeld) {
      retired.reject(new CallError("closedSession", "An earlier reply confirmed that the session closed."));
      await vi.advanceTimersByTimeAsync(0);
    }
    const question = editor.state()?.problem;
    const reason =
      ending === "unavailable" ? "sessionUnavailable" : ending === "closedSession" ? ending : "projectUncertain";
    const error = new CallError(reason, "The original delivery reported custody loss.");
    original.reject(error);
    await vi.advanceTimersByTimeAsync(0);
    if (ending === "other question") {
      expect(editor.state()?.problem).toBe(question);
      expect(editor.project().status).toBe("ready");
      await editor.perform({ do: "cancel" });
      await editor.idle();
      expect(editor.project()).toMatchObject({ status: "uncertain", error: error.message });
      // The unrelated Escape performed its guarded Read of the same score.
      expect(editor.state()?.page).toStrictEqual(visible);
    } else {
      await editor.idle();
      expect(editor.project().status).toBe("ready");
      expect(editor.state()?.page).toBe(visible);
    }
    expect(
      desk?.state().active?.editor === editor || desk?.state().active?.editor.project().status !== "uncertain",
    ).toBe(true);
  } finally {
    original.reject(new Error("Fixture delivery retired."));
    if (twoHeld) retired.reject(new Error("Fixture delivery retired."));
    vi.useRealTimers();
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true, force: true });
  }
});

test("late custody releases this submission's own lost-reply decision without a key", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-custody-decision-"));
  const writer = startManagedRust(library);
  const original = deferred<Submitted>();
  const entered = deferred<void>();
  let sends = 0;
  let fault = false;
  const desk = new DocumentDesk({
    ...writer,
    submit: async (intent, request) => {
      if (!fault) return writer.submit(intent, request);
      if (++sends !== 1) throw new Error("Retry lost before reply.");
      await writer.submit(intent, request);
      entered.resolve();
      return original.promise;
    },
  });
  const cleanUp = { editor: undefined as Editor | undefined };
  try {
    await desk.start();
    const document = desk.state().active;
    if (!document) throw new Error("Missing mounted editor.");
    const { editor, id } = document;
    cleanUp.editor = editor;
    await enterFret(editor, 3);
    await desk.save(id);
    fault = true;
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    void editor.perform({ do: "undo" });
    await entered.promise;
    await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS);
    expect(state(editor).problem?.kind).toBe("lost");
    const error = new CallError("projectUncertain", "The held edit lost write custody.");
    original.reject(error);
    await vi.advanceTimersByTimeAsync(0);
    expect(editor.project()).toMatchObject({ status: "uncertain", error: error.message });
    expect(state(editor).problem).toBeNull();
    await editor.idle();
    await desk.requestClose(id);
    expect(desk.state().prompt).toMatchObject({ id, uncertain: true });
  } finally {
    original.reject(new Error("Fixture delivery retired."));
    if (cleanUp.editor?.state()?.problem?.kind === "lost") await cleanUp.editor.perform({ do: "cancel" });
    vi.useRealTimers();
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true, force: true });
  }
});

test.each([
  ["undo", "closedSession", "immediate"],
  ["undo", "projectUncertain", "immediate"],
  ["undo", "closedSession", "late"],
  ["undo", "projectUncertain", "late"],
  ["ghost", "closedSession", "immediate"],
  ["ghost", "projectUncertain", "immediate"],
  ["ghost", "closedSession", "late"],
  ["ghost", "projectUncertain", "late"],
] as const)("%s retires its live invocation when %s arrives first (%s)", async (kind, firstError, route) => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-terminal-order-"));
  const writer = startManagedRust(library);
  const responses = [deferred<Submitted>(), deferred<Submitted>()];
  const retryStarted = deferred<void>();
  const calls: [Intent, PageRequest][] = [];
  const closeCalls: string[] = [];
  let capturing = false;
  const desk = new DocumentDesk({
    ...writer,
    project: (request) => {
      closeCalls.push(request.action);
      return writer.project(request);
    },
    submit: (intent, request) => {
      if (!capturing) return writer.submit(intent, request);
      calls.push([intent, request]);
      if (calls.length === 2) retryStarted.resolve();
      const response = responses[calls.length - 1];
      return response?.promise ?? Promise.reject(new Error("No answer to a further attempt."));
    },
  });
  const cleanUp: { editor?: Editor } = {};
  try {
    await desk.start();
    const document = desk.state().active;
    if (!document) throw new Error("Missing mounted editor.");
    const { editor, id } = document;
    cleanUp.editor = editor;
    await enterFret(editor, 3);
    await desk.save(id);
    const original = state(editor).page;
    expect(original.project).toMatchObject({ id: "1", dirty: false });
    capturing = true;
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });

    let edit = kind === "ghost" ? choose(editor, "ghost") : editor.perform({ do: "undo" });
    await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS);
    if (kind === "ghost") {
      await edit;
      edit = editor.perform({ do: "confirm" });
    }
    await retryStarted.promise;
    if (route === "late") {
      await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS);
      await edit;
      expect(state(editor).problem?.message).toMatch(/unknown/i);
    }
    expect(editor.documentCloseBlock()).toBeTruthy();

    const [submission, retry] = calls;
    if (!submission || !retry) throw new Error("Missing held deliveries.");
    expect(retry).toEqual(submission);
    // Both attempts reach Rust. The second yields the exact receipt without another edit.
    const committed = await writer.submit(...submission);
    const replay = await writer.submit(...retry);
    expect(replay.reply).toEqual(committed.reply);
    expect(committed.page.score.revision).toBe(String(BigInt(original.score.revision) + 1n));
    await expect(
      writer.project({
        action: "closeProject",
        session: committed.page.score.session,
        revision: committed.page.score.revision,
        operation: operation(),
        discard: true,
      }),
    ).resolves.toMatchObject({ kind: "closed", session: original.score.session });

    const authority = {
      closedSession: new CallError("closedSession", "The owning session has closed."),
      projectUncertain: new CallError("projectUncertain", "The late delivery could not confirm custody."),
    };
    const secondError = firstError === "closedSession" ? "projectUncertain" : "closedSession";
    if (route === "immediate") {
      // The active (second) transport reports the first error. This also covers
      // the technique catch when its raw failure disagrees with settled evidence.
      responses[1]?.reject(authority[firstError]);
      responses[0]?.reject(authority[secondError]);
    } else {
      responses[0]?.reject(authority[firstError]);
      responses[1]?.reject(authority[secondError]);
    }
    await vi.advanceTimersByTimeAsync(0);
    if (kind === "undo" && state(editor).problem?.kind === "lost") {
      await editor.perform({ do: "confirm" });
    }
    await editor.idle();
    expect(editor.project().status).toBe("ready");
    expect(state(editor).barNotice).toEqual(expect.stringMatching(/no longer available/i));
    expect(state(editor).page.score.revision).toBe(original.score.revision);
    expect(editor.documentCloseBlock()).toBeNull();

    const issued = route === "late" && kind === "undo" ? 3 : 2;
    expect(calls).toHaveLength(issued);
    await editor.perform({ do: "digit", digit: 8 });
    expect(calls).toHaveLength(issued);
    await desk.requestClose(id);
    expect(desk.state().prompt?.uncertain).not.toBe(true);
    expect(closeCalls).not.toContain("leaveUncertain");
  } finally {
    for (const response of responses) response.reject(new Error("Fixture delivery retired."));
    const editor = cleanUp.editor;
    if (editor?.state()?.problem?.kind === "lost") await editor.perform({ do: "cancel" });
    vi.useRealTimers();
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true, force: true });
  }
});
