import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isStandardBass, type PartView } from "@too-loud/notation-adapter";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  type BarContextChoice,
  confirmsBassOpening,
  currentBar,
  currentCell,
  currentStop,
  type DocumentLifecycle,
  Editor,
  openingPage,
  pitchAtCaret,
  selectedNote,
  voiceNumbers,
} from "../src/editor/editor.ts";
import { validProjectedPage } from "../src/editor/restore-version.ts";
import { parseOpenPitch } from "../src/editor/tuning.ts";
import type { GuitarPreset, Page, StructureAction } from "../src/session/protocol.ts";
import { enterFret, operation, requestFor, startManagedRust, state, structure } from "./guitar-test.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

const placed = () => true;

function track(page: Page, index = page.score.parts.length - 1) {
  const part = page.score.parts[index];
  if (!part?.staves[0]) throw new Error("Missing test track.");
  return { ...part, staff: part.staves[0].staff };
}

function addBass(page: Page): Extract<StructureAction, { do: "addGuitar" }> {
  const part = page.score.parts.find(({ staves }) => staves[0]?.staff === page.staff);
  if (!part) throw new Error("Missing active part.");
  return { do: "addGuitar", part: part.part, preset: "bass4" };
}

async function apply(editor: Editor, action: StructureAction) {
  const { draft, result } = await structure(editor, action);
  expect(result).toEqual({ kind: "applied" });
  expect(editor.finishStructure(draft)).toBe(true);
}

async function context(editor: Editor, choice: BarContextChoice) {
  const draft = editor.beginBarContext(state(editor), choice.kind, placed);
  if (!draft) throw new Error("Missing context draft.");
  expect(await editor.applyBarContext(draft, choice, placed)).toEqual({ kind: "applied" });
  expect(editor.finishBarContext(draft)).toBe(true);
}

async function setString(editor: Editor, string: number) {
  await editor.perform({ do: "view", view: "tab" });
  const before = state(editor);
  const { measure, onset } = currentStop(before);
  await editor.perform({
    do: "click",
    click: {
      score: before.page.score,
      staff: before.page.staff,
      measure,
      onset,
      view: "tab",
      inside: null,
      string,
      place: null,
      note: null,
    },
  });
  expect(state(editor).string).toBe(string);
}

async function staffPlace(editor: Editor, place: number) {
  const before = state(editor);
  const { measure, onset } = currentStop(before);
  await editor.perform({
    do: "click",
    click: {
      score: before.page.score,
      staff: before.page.staff,
      measure,
      onset,
      view: "staff",
      inside: null,
      string: null,
      place,
      note: null,
    },
  });
}

/** Mutate a clone of a genuine wire projection, including values excluded by its static type. */
function changeProjection(page: Page, change: (page: Page, part: PartView) => void): Page {
  const result = structuredClone(page);
  change(result, track(result));
  return result;
}

function ambiguousBassLane(page: Page): Page {
  return changeProjection(page, (changed, bass) => {
    const guitar = track(changed, 0);
    if (!bass.staves[0]) throw new Error("Missing bass staff.");
    Reflect.set(bass.staves[0], "staff", guitar.staff);
    Reflect.set(changed, "staff", guitar.staff);
  });
}

test("the blank bass opens with four linked octaves, enterable endpoints and atomic rejections", async () => {
  const editor = new Editor(rust);
  await editor.open("bass4");
  expect(confirmsBassOpening(state(editor).page)).toBe(true);
  expect(editor.bassAuditionAvailable()).toBe(true);
  expect(editor.tuningAvailable()).toBe(false);
  expect(editor.capoAvailable()).toBe(false);
  expect(editor.beginCapo(state(editor))).toBeNull();
  expect(editor.beginTuning(state(editor))).toBeNull();

  for (const [string, midi, name, octave, place] of [
    [4, 28, "E", 2, -2],
    [3, 33, "A", 2, 1],
    [2, 38, "D", 3, 4],
    [1, 43, "G", 3, 7],
  ] as const) {
    await setString(editor, string);
    await enterFret(editor, 0);
    const note = selectedNote(state(editor));
    expect(note).toMatchObject({ midi, written: { step: name, alteration: 0, octave }, stop: { string, fret: 0 } });
    await editor.perform({ do: "view", view: "staff" });
    expect(state(editor).place).toBe(place);
    expect(selectedNote(state(editor))).toEqual(note);
    await editor.perform({ do: "time", by: 1 });
  }
  await editor.perform({ do: "goto", bar: 2 });
  await setString(editor, 1);
  await enterFret(editor, 20);
  const top = selectedNote(state(editor));
  expect(top).toMatchObject({
    midi: 63,
    written: { step: "D", alteration: 1, octave: 5 },
    stop: { string: 1, fret: 20 },
  });
  const revision = state(editor).page.score.revision;
  await editor.perform({ do: "digit", digit: 2 });
  await editor.perform({ do: "digit", digit: 1 });
  expect(state(editor).problem).toMatchObject({ kind: "refused" });
  expect(state(editor).page.score.revision).toBe(revision);
  expect(selectedNote(state(editor))).toEqual(top);

  await editor.perform({ do: "view", view: "staff" });
  await context(editor, { kind: "key", fifths: -7 });
  expect(selectedNote(state(editor))).toEqual(top);
  await context(editor, { kind: "clef", clef: "treble" });
  expect(selectedNote(state(editor))).toEqual(top);
  expect(pitchAtCaret(state(editor))).toEqual(top?.written);
  await context(editor, { kind: "clef", clef: "inherit" });
  expect(currentBar(state(editor)).clef).toBe("bassOctaveDown");
  expect(state(editor).place).toBe(18);

  await editor.perform({ do: "time", by: 1 });
  await staffPlace(editor, -50);
  expect(pitchAtCaret(state(editor))).toEqual({ step: "F", octave: 2, alteration: -1 });
  await context(editor, { kind: "key", fifths: -2 });
  await setString(editor, 4);
  await staffPlace(editor, -50);
  expect(pitchAtCaret(state(editor))).toEqual({ step: "E", octave: 2, alteration: 0 });
  await editor.perform({ do: "confirm" });
  expect(selectedNote(state(editor))).toMatchObject({ midi: 28, stop: { string: 4, fret: 0 } });
  await editor.perform({ do: "semitone", by: -1 });
  expect(state(editor).problem?.kind).toBe("refused");
  expect(selectedNote(state(editor))).toMatchObject({ midi: 28, stop: { string: 4, fret: 0 } });

  await editor.perform({ do: "time", by: 1 });
  await setString(editor, 1);
  await enterFret(editor, 20);
  const flat = selectedNote(state(editor));
  expect(flat).toMatchObject({ midi: 63, written: { step: "E", octave: 5, alteration: -1 } });
  await editor.perform({ do: "view", view: "staff" });
  await context(editor, { kind: "key", fifths: "inherit" });
  expect(state(editor).place).toBe(19);
  expect(pitchAtCaret(state(editor))).toEqual(flat?.written);
  await editor.perform({ do: "semitone", by: 1 });
  expect(state(editor).problem?.kind).toBe("refused");
  expect(selectedNote(state(editor))).toEqual(flat);
});

test("an empty staff position offers only real alternative bass strings and keeps a chosen fingering linked", async () => {
  const editor = new Editor(rust);
  await editor.open("bass4");
  await editor.perform({ do: "view", view: "staff" });
  await staffPlace(editor, 1);
  const choosing = editor.perform({ do: "confirm" });
  await vi.waitFor(() =>
    expect(state(editor).problem).toMatchObject({
      kind: "choose",
      choices: [
        { string: 3, fret: 0 },
        { string: 4, fret: 5 },
      ],
    }),
  );
  expect(state(editor).page.canUndo).toBe(false);
  await editor.perform({ do: "choose", index: 1 });
  await choosing;
  const note = selectedNote(state(editor));
  expect(note).toMatchObject({ midi: 33, stop: { string: 4, fret: 5 } });
  await editor.perform({ do: "view", view: "tab" });
  expect(state(editor).string).toBe(4);
  expect(selectedNote(state(editor))).toEqual(note);
  await enterFret(editor, 6);
  expect(selectedNote(state(editor))).toMatchObject({ note: note?.note, midi: 34 });
  await editor.perform({ do: "time", by: 1 });
  await editor.perform({ do: "base", base: "eighth" });
  await editor.perform({ do: "rest" });
  expect(currentCell(state(editor))).toMatchObject({ kind: "rest", value: { base: "eighth" } });
});

test("a bass sibling preserves electric retune and guitar capo through the existing controls", async () => {
  const editor = new Editor(
    {
      ...rust,
      preview: async () => {
        throw new Error("The recording player should not request audio.");
      },
    },
    (_prepare, changed) => ({
      play: async () => changed({ phase: "playing", bar: 1, progress: 0, message: null }),
      dispose: () => {},
    }),
  );
  await editor.open("electricGuitar9");
  const guitar = track(state(editor).page);
  await setString(editor, 9);
  await enterFret(editor, 0);
  const original = selectedNote(state(editor));
  await apply(editor, addBass(state(editor).page));
  const bass = track(state(editor).page);
  expect(isStandardBass(bass.instrument)).toBe(true);
  expect(state(editor)).toMatchObject({ string: 4, page: { staff: bass.staff, voice: 1 } });
  expect(editor.bassAuditionAvailable()).toBe(true);
  await editor.play();
  expect(editor.playback().phase).toBe("playing");
  expect(editor.bassAuditionAvailable()).toBe(false);
  expect(editor.tuningAvailable()).toBe(false);
  expect(editor.capoAvailable()).toBe(false);
  editor.stopPlayback();

  await apply(editor, { do: "addVoice", staff: bass.staff, voice: 4 });
  expect(voiceNumbers(state(editor))).toEqual([1, 4]);
  await editor.perform({ do: "undo" });
  expect(voiceNumbers(state(editor))).toEqual([1]);
  await editor.perform({ do: "redo" });
  expect(state(editor).page.voice).toBe(4);
  expect(await editor.selectVoice(1, state(editor))).toBe(true);
  expect(await editor.selectTrack(guitar.staff, state(editor).page.score)).toBe(true);
  await setString(editor, 9);
  expect(selectedNote(state(editor))).toEqual(original);
  expect(editor.bassAuditionAvailable()).toBe(false);

  const tuning = editor.beginTuning(state(editor));
  if (!tuning) throw new Error("Missing electric tuning draft.");
  const lower = parseOpenPitch("C1");
  if (!lower) throw new Error("Missing test pitch.");
  expect(await editor.applyTuning(tuning, [...tuning.tuning.slice(0, 8), lower], "frets", [])).toEqual({
    kind: "applied",
  });
  expect(editor.finishTuning(tuning)).toBe(true);
  expect(selectedNote(state(editor))).toMatchObject({ note: original?.note, midi: 24 });
  const capo = editor.beginCapo(state(editor));
  if (!capo) throw new Error("Missing guitar capo draft.");
  expect(await editor.applyCapo(capo, 2, "frets", [])).toEqual({ kind: "applied" });
  expect(editor.finishTuning(capo)).toBe(true);
  expect(selectedNote(state(editor))).toMatchObject({ note: original?.note, midi: 26 });
  expect(track(state(editor).page).instrument).toEqual(bass.instrument);
});

test.each([
  "missing tag",
  "electric tag",
  "wrong spelling",
  "wrong order",
  "partial setup",
  "other preset",
  "wrong clef",
  "missing staff positions",
  "missing voice metadata",
  "truncated blank bar",
  "duplicate part",
  "wrong landing",
  "foreign transaction",
] as const)("a %s in the Add response cannot confirm it or release Close protection", async (fault) => {
  let corrupt = true;
  let wrongPreset: PartView["instrument"];
  const damage = (page: Page) =>
    changeProjection(page, (changed, part) => {
      const { instrument } = part;
      const original = track(changed, 0);
      if (instrument.kind !== "fretted" || changed.score.parts.length !== 2) throw new Error("Missing added part.");
      switch (fault) {
        case "missing tag":
          Reflect.deleteProperty(instrument, "standardBass");
          break;
        case "electric tag":
          Reflect.set(instrument, "electricGuitar", true);
          break;
        case "wrong spelling":
          Object.assign(instrument.strings[0]?.open ?? {}, { step: "F", alteration: 2 });
          break;
        case "wrong order":
          Reflect.set(instrument, "strings", [...instrument.strings].reverse());
          break;
        case "partial setup":
          Reflect.set(instrument, "strings", instrument.strings.slice(0, 3));
          break;
        case "other preset":
          Reflect.set(changed.score.parts[1] ?? {}, "instrument", wrongPreset);
          break;
        case "wrong clef":
          for (const bar of part.staves[0]?.bars ?? []) Reflect.set(bar, "clef", "treble");
          break;
        case "missing staff positions":
          for (const bar of part.staves[0]?.bars ?? []) Reflect.set(bar, "ladder", []);
          break;
        case "missing voice metadata":
          Reflect.deleteProperty(part.staves[0]?.bars.at(-1)?.voices[0] ?? {}, "cellCount");
          break;
        case "truncated blank bar": {
          const bar = part.staves[0]?.bars[1];
          const lane = bar?.voices[0];
          if (!lane) throw new Error("Missing test bar.");
          Object.assign(lane, { cells: lane.cells.slice(0, 3), cellCount: 3 });
          if (changed.staff === part.staves[0]?.staff) {
            Reflect.set(
              changed,
              "stops",
              changed.stops.filter(({ number, onset }) => number !== 2 || onset !== "3"),
            );
          }
          break;
        }
        case "duplicate part":
          Reflect.set(changed.score.parts[1] ?? {}, "part", original.part);
          break;
        case "wrong landing":
          Reflect.set(changed, "staff", original.staff);
          break;
        case "foreign transaction":
          // Keep the independent read from implicitly confirming the rejected receipt.
          Reflect.set(changed, "lastOperation", null);
          break;
      }
    });
  const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
    const answer = await rust.submit(intent, request);
    if (!corrupt || answer.reply.result !== "done" || answer.reply.change.kind !== "edited") return answer;
    if (fault === "foreign transaction")
      return { ...answer, reply: { ...answer.reply, change: { ...answer.reply.change, transaction: "s999t1" } } };
    return { ...answer, page: damage(answer.page) };
  });
  const editor = new Editor({
    ...rust,
    submit,
    read: async (session, request) => {
      const page = await rust.read(session, request);
      return corrupt ? damage(page) : page;
    },
  });
  await editor.open("guitar");
  const before = state(editor);
  wrongPreset = track(before.page).instrument;
  const { draft, result } = await structure(editor, addBass(before.page));
  expect(result).toMatchObject({ kind: "uncertain" });
  expect(state(editor)).toBe(before);
  expect(editor.bassAuditionAvailable()).toBe(false);
  expect(editor.finishStructure(draft)).toBe(false);
  expect(editor.documentBlock("close")).toMatchObject({ kind: "other" });
  corrupt = false;
  expect(await editor.checkStructure(draft)).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(fault === "wrong landing" ? 2 : 3);
  for (const [intent, page] of submit.mock.calls) {
    expect(intent).toBe(submit.mock.calls[0]?.[0]);
    expect(page).toBe(submit.mock.calls[0]?.[1]);
  }
  expect(editor.finishStructure(draft)).toBe(true);
  expect(state(editor).page.score.parts).toHaveLength(2);
});

test.each(["Undo", "a later explicit clef", "Undo before the original answer arrives"] as const)(
  "an Add receipt after %s cannot install its historical placement",
  async (change) => {
    const submit = vi.fn<RustPort["submit"]>(rust.submit);
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitar");
    await enterFret(editor, 0);
    const before = state(editor);
    const original = selectedNote(before);
    const { measure, number } = currentStop(before);
    submit.mockClear();
    let superseded: Page | undefined;
    submit.mockImplementationOnce(async (intent, request) => {
      const accepted = await rust.submit(intent, request);
      expect(accepted.reply.result).toBe("done");
      const latest = await rust.submit(
        {
          session: intent.session,
          expected: accepted.page.score.revision,
          operation: operation(),
          action:
            change !== "a later explicit clef"
              ? { do: "undo" }
              : {
                  do: "edit",
                  edits: [
                    {
                      do: "setClef",
                      staff: accepted.page.staff,
                      at: { measure, number },
                      clef: "treble",
                    },
                  ],
                },
        },
        requestFor(accepted.page),
      );
      expect(latest.reply.result).toBe("done");
      superseded = latest.page;
      if (change === "Undo before the original answer arrives") return accepted;
      throw new Error("The Add reply was lost after acceptance.");
    });
    const { draft, result } = await structure(editor, addBass(before.page));
    expect(superseded?.score.revision).toBe("3");
    expect(result).toMatchObject({ kind: "conflict" });
    if (change === "Undo before the original answer arrives") expect(submit).toHaveBeenCalledOnce();
    else {
      expect(submit).toHaveBeenCalledTimes(2);
      expect(submit.mock.calls[1]?.[0]).toBe(submit.mock.calls[0]?.[0]);
      expect(submit.mock.calls[1]?.[1]).toBe(submit.mock.calls[0]?.[1]);
    }
    expect(editor.finishStructure(draft)).toBe(true);
    expect(state(editor).page.staff).toBe(before.page.staff);
    expect(state(editor).page.score.revision).toBe("3");
    expect(selectedNote(state(editor))).toEqual(original);
    expect(state(editor).page.canRedo).toBe(change !== "a later explicit clef");
    if (change !== "a later explicit clef") {
      expect(state(editor).page.score.parts).toHaveLength(1);
      await editor.perform({ do: "redo" });
      expect(state(editor).page.score.parts).toHaveLength(2);
    } else {
      const bass = track(state(editor).page);
      expect(isStandardBass(bass.instrument)).toBe(true);
      expect(bass.staves[0]?.bars[0]?.clef).toBe("treble");
    }
  },
);

test("the blank opening requires a complete neutral staff ladder", async () => {
  const page = await rust.open("bass4", openingPage());
  expect(confirmsBassOpening(page)).toBe(true);
  const empty = changeProjection(page, (_changed, part) => {
    for (const bar of part.staves[0]?.bars ?? []) Reflect.set(bar, "ladder", []);
  });
  expect(confirmsBassOpening(empty)).toBe(false);
  const wrongOctave = changeProjection(page, (_changed, part) => {
    const low = part.staves[0]?.bars[0]?.ladder[0];
    if (!low) throw new Error("Missing first staff position.");
    Reflect.set(low.pitch, "octave", 3);
  });
  expect(confirmsBassOpening(wrongOctave)).toBe(false);
});

test.each(["missing cell count", "wrong cell count", "denied gap"] as const)(
  "the blank Bass opening rejects %s in Voice 1 of bar 8",
  async (fault) => {
    const page = await rust.open("bass4", openingPage());
    expect(confirmsBassOpening(page)).toBe(true);
    const damaged = changeProjection(page, (_changed, part) => {
      const lane = part.staves[0]?.bars[7]?.voices[0];
      if (!lane) throw new Error("Missing blank Voice 1 of bar 8.");
      expect(lane).toMatchObject({ cellCount: 4, hasGap: true });
      if (fault === "missing cell count") Reflect.deleteProperty(lane, "cellCount");
      else if (fault === "wrong cell count") Reflect.set(lane, "cellCount", 3);
      else Reflect.set(lane, "hasGap", false);
    });
    const editor = new Editor({ ...rust, open: async () => damaged });
    await expect(editor.open("bass4")).rejects.toThrow("blank bass");
    expect(editor.state()).toBeNull();
    expect(editor.bassAuditionAvailable()).toBe(false);
  },
);

test("a lost Add needs its exact replay receipt and a clean read at the new named staff", async () => {
  let delivered = false;
  const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
    const answer = await rust.submit(intent, request);
    expect(answer.reply.result).toBe("done");
    if (delivered) return answer;
    throw new Error("No Add reply reached this editor.");
  });
  let corrupt = true;
  const read = vi.fn<RustPort["read"]>(async (session, request) => {
    const page = await rust.read(session, request);
    if (!corrupt) return page;
    return changeProjection(page, (_changed, part) => {
      for (const bar of part.staves[0]?.bars ?? []) Reflect.set(bar, "clef", "treble");
    });
  });
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitar");
  const before = state(editor);
  const { draft, result } = await structure(editor, addBass(before.page));
  expect(result).toMatchObject({ kind: "uncertain" });
  expect(state(editor)).toBe(before);
  delivered = true;
  expect(await editor.checkStructure(draft)).toMatchObject({ kind: "uncertain" });
  expect(state(editor)).toBe(before);
  corrupt = false;
  expect(await editor.checkStructure(draft)).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(3);
  expect(submit.mock.calls[2]?.[0]).toBe(submit.mock.calls[0]?.[0]);
  expect(editor.finishStructure(draft)).toBe(true);
  const bass = track(state(editor).page);
  expect(read.mock.calls.at(-1)?.[1]).toMatchObject({ staff: bass.staff, voice: 1 });
  expect(state(editor).page.staff).toBe(bass.staff);
  expect(currentBar(state(editor)).clef).toBe("bassOctaveDown");
});

test.each([false, true])(
  "when all Add replies are lost, exact original and named reads recover the same operation (faulty named read: %s)",
  async (initialFault) => {
    let activeBass: string | undefined;
    let faulty = initialFault;
    const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
      const answer = await rust.submit(intent, request);
      expect(answer.reply.result).toBe("done");
      activeBass = answer.page.staff;
      throw new Error("Every Add response was lost.");
    });
    const read = vi.fn<RustPort["read"]>(async (session, request) => {
      const page = await rust.read(session, request);
      if (!faulty || request.staff !== activeBass) return page;
      return changeProjection(page, (_changed, part) => {
        Reflect.set(part.staves[0]?.bars[0] ?? {}, "ladder", []);
      });
    });
    const editor = new Editor({ ...rust, submit, read });
    await editor.open("guitar");
    const before = state(editor);
    const { draft, result } = await structure(editor, addBass(before.page));
    if (initialFault) {
      expect(result.kind).toBe("uncertain");
      expect(state(editor)).toBe(before);
      expect(editor.documentCloseBlock()).toMatch(/track or voice change/);
      faulty = false;
      expect(await editor.checkStructure(draft)).toEqual({ kind: "applied" });
    } else {
      expect(result).toEqual({ kind: "applied" });
    }
    expect(submit).toHaveBeenCalledTimes(2);
    expect(submit.mock.calls[0]?.[0]).toBe(submit.mock.calls[1]?.[0]);
    expect(read.mock.calls.map(([, request]) => request.staff)).toEqual(
      initialFault ? [before.page.staff, activeBass, before.page.staff, activeBass] : [before.page.staff, activeBass],
    );
    expect(state(editor).page).toMatchObject({ staff: activeBass, score: { revision: "1" } });
    expect(state(editor).page.score.parts).toHaveLength(2);
    expect(editor.finishStructure(draft)).toBe(true);
  },
);

function withBassStaffAlias(page: Page, alias: string): Page {
  return changeProjection(page, (changed, bass) => {
    const staff = bass.staves[0];
    if (!staff) throw new Error("Missing added staff.");
    if (changed.staff === staff.staff) Reflect.set(changed, "staff", alias);
    Reflect.set(staff, "staff", alias);
  });
}

test.each(["original reply", "origin read"] as const)(
  "Check replaces the invalid bass staff from the %s after a verified origin read",
  async (source) => {
    const alias = "s1f99999";
    let injected = false;
    let added: Page | undefined;
    const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
      const answer = await rust.submit(intent, request);
      added = answer.page;
      if (source === "origin read") throw new Error("Every Add response was lost.");
      injected = true;
      return { ...answer, page: withBassStaffAlias(answer.page, alias) };
    });
    const read = vi.fn<RustPort["read"]>(async (session, request) => {
      const page = await rust.read(session, request);
      if (injected || !added || page.score.parts.length !== 2) return page;
      injected = true;
      return withBassStaffAlias(page, alias);
    });
    const editor = new Editor({ ...rust, submit, read });
    await editor.open("guitar");
    const before = state(editor);
    const { draft, result } = await structure(editor, addBass(before.page));
    expect(result.kind).toBe("uncertain");
    expect(state(editor)).toBe(before);
    expect(editor.documentCloseBlock()).toMatch(/track or voice change/);
    expect(editor.finishStructure(draft)).toBe(false);
    const realStaff = added?.staff;
    if (!realStaff) throw new Error("Missing Host Add evidence.");
    expect(read.mock.calls.map(([, request]) => request.staff)).toEqual(
      source === "origin read" ? [before.page.staff, alias, before.page.staff] : [alias, before.page.staff],
    );
    expect(await editor.checkStructure(draft)).toEqual({ kind: "applied" });
    expect(read.mock.calls.at(-1)?.[1]).toMatchObject({ staff: realStaff, voice: 1 });
    expect(submit).toHaveBeenCalledTimes(source === "origin read" ? 2 : 1);
    expect(submit.mock.calls.every(([intent]) => intent === submit.mock.calls[0]?.[0])).toBe(true);
    expect(editor.finishStructure(draft)).toBe(true);
    const host = await rust.read(before.page.score.session, requestFor(before.page));
    expect(host.score).toEqual(state(editor).page.score);
    expect(host.score.revision).toBe("1");
    expect(host.score.parts).toHaveLength(2);
    expect(state(editor).page.staff).toBe(realStaff);
  },
);

test("an origin page with the wrong operation or session cannot replace an invalid Bass landing", async () => {
  const alias = "s1f99999";
  let fault: "operation" | "session" | null = "operation";
  const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
    const answer = await rust.submit(intent, request);
    return { ...answer, page: withBassStaffAlias(answer.page, alias) };
  });
  const read = vi.fn<RustPort["read"]>(async (session, request) => {
    const page = await rust.read(session, request);
    if (fault === "operation") return { ...page, lastOperation: operation() };
    if (fault === "session") return { ...page, score: { ...page.score, session: "s999", revision: "9000" } };
    return page;
  });
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitar");
  const before = state(editor);
  const { draft, result } = await structure(editor, addBass(before.page));
  expect(result.kind).toBe("uncertain");
  fault = "session";
  expect((await editor.checkStructure(draft)).kind).toBe("uncertain");
  expect(read.mock.calls.map(([, request]) => request.staff)).toEqual([
    alias,
    before.page.staff,
    alias,
    before.page.staff,
  ]);
  expect(state(editor)).toBe(before);
  expect(editor.finishStructure(draft)).toBe(false);
  fault = null;
  expect((await editor.checkStructure(draft)).kind).toBe("uncertain");
  expect(await editor.checkStructure(draft)).toEqual({ kind: "applied" });
  expect(editor.finishStructure(draft)).toBe(true);
  expect(submit).toHaveBeenCalledOnce();
  const host = await rust.read(before.page.score.session, requestFor(before.page));
  expect(host.score).toEqual(state(editor).page.score);
  expect(host.score.revision).toBe("1");
  expect(host.score.parts).toHaveLength(2);
});

test("Check cannot install the historical Add after a verified newer Bass landing and a failed origin read", async () => {
  let readPhase: "initial" | "historical" | "current" = "initial";
  let earlyBass: Page | undefined;
  let earlyOrigin: Page | undefined;
  let newest: Page | undefined;
  const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
    const added = await rust.submit(intent, request);
    earlyBass = added.page;
    earlyOrigin = await rust.read(intent.session, request);
    const { measure, number } = currentStop(state(editor));
    const edited = await rust.submit(
      {
        session: intent.session,
        expected: earlyBass.score.revision,
        operation: operation(),
        action: {
          do: "edit",
          edits: [{ do: "setClef", staff: earlyBass.staff, at: { measure, number }, clef: "alto" }],
        },
      },
      requestFor(earlyBass),
    );
    expect(edited.reply.result).toBe("done");
    newest = edited.page;
    return added;
  });
  const read = vi.fn<RustPort["read"]>(async (session, request) => {
    if (!earlyBass || !earlyOrigin) throw new Error("Missing Add evidence.");
    const named = request.staff === earlyBass.staff;
    if (readPhase === "historical") return named ? earlyBass : earlyOrigin;
    if (readPhase === "initial" && !named) throw new Error("The origin read temporarily failed.");
    return rust.read(session, request);
  });
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitar");
  const before = state(editor);
  const { draft, result } = await structure(editor, addBass(before.page));
  expect(newest?.score.revision).toBe("2");
  expect(result.kind).toBe("uncertain");
  expect(state(editor)).toBe(before);
  readPhase = "historical";
  expect((await editor.checkStructure(draft)).kind).toBe("uncertain");
  expect(state(editor)).toBe(before);
  expect(editor.documentCloseBlock()).toMatch(/track or voice change/);
  expect(editor.finishStructure(draft)).toBe(false);
  readPhase = "current";
  expect((await editor.checkStructure(draft)).kind).toBe("conflict");
  expect(submit).toHaveBeenCalledOnce();
  expect(editor.finishStructure(draft)).toBe(true);
  expect(state(editor).page.staff).toBe(before.page.staff);
  expect(state(editor).page.score).toEqual(newest?.score);
  expect(track(state(editor).page).staves[0]?.bars[0]?.clef).toBe("alto");
  expect(state(editor).page.score.parts).toHaveLength(2);
  expect(read.mock.calls.map(([, request]) => request.staff)).toEqual([
    earlyBass?.staff,
    before.page.staff,
    before.page.staff,
    before.page.staff,
  ]);
});

test("reconciling a managed Add uses the current clipboard and keeps conservative Close protection", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-bass-add-save-"));
  const host = startManagedRust(library);
  try {
    let clipboard: Page["clipboard"];
    const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
      const answer = await host.submit(intent, request);
      if (intent.action.do !== "addGuitar") return answer;
      const { page } = answer;
      const bar = page.score.measures[0];
      if (!bar) throw new Error("Missing first bar.");
      const revision = page.score.revision;
      const saved = await host.project({ action: "save", session: intent.session, revision, operation: operation() });
      expect(saved).toMatchObject({ kind: "saved", project: { dirty: false } });
      const copied = await host.submit(
        {
          session: intent.session,
          expected: revision,
          operation: operation(),
          action: {
            do: "bars",
            command: "copy",
            from: { measure: bar.measure, number: 1 },
            to: { measure: bar.measure, number: 1 },
          },
        },
        requestFor(page),
      );
      expect(copied.reply.result).toBe("done");
      clipboard = copied.page.clipboard;
      return answer;
    });
    const editor = new Editor({ ...host, submit });
    await editor.open("guitar");
    expect(await editor.saveDocument()).toBe(true);
    await apply(editor, addBass(state(editor).page));
    expect(clipboard).toMatchObject({ count: 1 });
    expect(state(editor).page.clipboard).toEqual(clipboard);
    expect(state(editor).page.project?.dirty).toBe(true);
    expect(await editor.saveDocument()).toBe(true);
    expect(state(editor).page.project?.dirty).toBe(false);
  } finally {
    host.end();
    await host.exited;
    await rm(library, { recursive: true });
  }
});

test("first attachment checks the blank profile and a retired activation cannot dispatch after coming back", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-bass-opening-"));
  const host = startManagedRust(library);
  try {
    let activation: number | undefined = 1;
    const documents: DocumentLifecycle = {
      activationOf: () => activation,
      opened: vi.fn(),
      existing: vi.fn(async () => {}),
    };
    const open = vi.fn(host.open).mockImplementationOnce(async (score, request, intention) => {
      const page = await host.open(score, request, intention);
      return changeProjection(page, (changed) => {
        Reflect.set(changed.score.measures[0] ?? {}, "meter", { beats: 2, unit: 4 });
      });
    });
    const submit = vi.fn(host.submit);
    const editor = new Editor({ ...host, open, submit }, undefined, documents);
    await expect(editor.open("bass4")).rejects.toThrow("blank bass");
    expect(editor.state()).toBeNull();
    await expect(editor.open("guitar")).rejects.toThrow("previous Open");
    await editor.open("bass4");
    expect(open).toHaveBeenCalledTimes(2);
    expect(open.mock.calls[1]?.[2]).toBe(open.mock.calls[0]?.[2]);
    const before = state(editor);
    const draft = editor.beginStructure(before, addBass(before.page));
    if (!draft) throw new Error("Missing Bass Add draft.");
    activation = undefined;
    expect(editor.bassAuditionAvailable()).toBe(false);
    activation = 2;
    expect(await editor.applyStructure(draft, placed)).toMatchObject({ kind: "conflict" });
    expect(submit).not.toHaveBeenCalled();
    expect(state(editor)).toBe(before);
    expect(editor.finishStructure(draft)).toBe(true);
    expect(editor.bassAuditionAvailable()).toBe(true);
    activation = undefined;
    expect(editor.bassAuditionAvailable()).toBe(false);
    expect(editor.beginStructure(before, addBass(before.page))).toBeNull();
  } finally {
    host.end();
    await host.exited;
    await rm(library, { recursive: true });
  }
});

test("an existing bass with written music and clef is valid for Restore and the managed reader", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-bass-reopen-"));
  const writer = startManagedRust(library);
  try {
    const editor = new Editor(writer);
    await editor.open("guitar");
    await setString(editor, 6);
    await enterFret(editor, 0);
    expect(await editor.saveDocument()).toBe(true);
    const id = state(editor).page.project?.id;
    if (!id) throw new Error("Missing saved project.");
    await apply(editor, addBass(state(editor).page));
    expect(state(editor).page.project).toEqual({ id, dirty: true });
    await setString(editor, 4);
    await enterFret(editor, 0);
    await context(editor, { kind: "clef", clef: "alto" });
    expect(await editor.saveDocument()).toBe(true);
    writer.end();
    await writer.exited;

    const reader = startManagedRust(library);
    try {
      const reopened = new Editor(reader);
      await reopened.open("guitar");
      await reopened.openProject(id);
      expect(reopened.project()).toMatchObject({ error: null, prompt: null });
      const page = state(reopened).page;
      expect(state(reopened).score).toBe("project");
      expect(confirmsBassOpening(page)).toBe(false);
      expect(validProjectedPage(page)).toBe(true);
      const untrusted = new Editor(reader, undefined, {
        activationOf: () => 1,
        opened: vi.fn(),
        existing: vi.fn(async () => {}),
      });
      expect(() =>
        untrusted.attachDocumentPage("project", { ...ambiguousBassLane(page), tabbed: true, scratchDirty: false }),
      ).toThrow("invalid bass projection");
      expect(untrusted.state()).toBeNull();
      expect(untrusted.bassAuditionAvailable()).toBe(false);
      const malformed = changeProjection(page, (_changed, part) => {
        Reflect.set(part.instrument, "capo", 1);
      });
      expect(validProjectedPage(malformed)).toBe(false);
      const bass = track(page);
      expect(await reopened.selectTrack(bass.staff, page.score)).toBe(true);
      await setString(reopened, 4);
      expect(currentBar(state(reopened)).clef).toBe("alto");
      expect(selectedNote(state(reopened))).toMatchObject({ midi: 28, stop: { string: 4, fret: 0 } });
      expect(reopened.bassAuditionAvailable()).toBe(true);
    } finally {
      reader.end();
      await reader.exited;
    }
  } finally {
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true });
  }
});

test("an ordinary read with an ambiguous bass staff cannot replace the current named lane", async () => {
  let corrupt = false;
  const editor = new Editor({
    ...rust,
    read: async (session, request) => {
      const page = await rust.read(session, request);
      return corrupt ? ambiguousBassLane(page) : page;
    },
  });
  await editor.open("guitar");
  await apply(editor, addBass(state(editor).page));
  const before = state(editor).page;
  corrupt = true;
  await editor.perform({ do: "base", base: "eighth" });
  expect(state(editor).page).toBe(before);
  expect(isStandardBass(track(state(editor).page).instrument)).toBe(true);
});

test("mixed structural limits count bass and guitar slots together", async () => {
  const editor = new Editor(rust);
  await editor.open("bass4");
  const opening = track(state(editor).page);
  expect(editor.beginStructure(state(editor), { do: "deletePart", part: opening.part, confirmed: true })).toBeNull();
  const presets: readonly GuitarPreset[] = ["guitar", "bass4", "electricGuitar6", "bass4", "guitar", "bass4", "bass4"];
  for (const preset of presets) await apply(editor, { do: "addGuitar", part: track(state(editor).page).part, preset });
  expect(state(editor).page.score.parts).toHaveLength(8);
  expect(editor.beginStructure(state(editor), addBass(state(editor).page))).toBeNull();
  const last = track(state(editor).page);
  expect(editor.beginStructure(state(editor), { do: "deletePart", part: last.part, confirmed: false })).toBeNull();
  await apply(editor, { do: "movePart", part: last.part, direction: "up" });
  expect(track(state(editor).page, 6).part).toBe(last.part);
  await apply(editor, { do: "deletePart", part: last.part, confirmed: true });
  expect(state(editor).page.score.parts).toHaveLength(7);
  await editor.perform({ do: "undo" });
  expect(track(state(editor).page, 6).part).toBe(last.part);
  await editor.perform({ do: "redo" });
  expect(state(editor).page.score.parts).toHaveLength(7);
});

test("the bass and guitar use the same whole-bar clipboard and canonical repeat grid", async () => {
  const editor = new Editor(rust);
  await editor.open("guitar");
  await setString(editor, 6);
  await enterFret(editor, 0);
  await apply(editor, addBass(state(editor).page));
  await setString(editor, 4);
  await enterFret(editor, 0);
  await context(editor, { kind: "meter", beats: 3, unit: 4 });

  const score = state(editor).page.score;
  const bar = score.measures[0];
  if (!bar) throw new Error("Missing source bar.");
  await editor.selectBars(bar, bar, score);
  await editor.bars("copy");
  expect(state(editor).page.clipboard?.count).toBe(1);
  editor.clearRange();
  await editor.perform({ do: "goto", bar: 2 });
  await editor.bars("pasteInsert");
  expect(state(editor).page.score.measureCount).toBe(9);
  expect(state(editor).page.score.measures[1]?.meter).toEqual({ beats: 3, unit: 4 });
  expect(state(editor).page.score.parts.map((part) => part.staves[0]?.bars[1]?.voices[0]?.cells[0])).toMatchObject([
    { kind: "notes", notes: [{ midi: 40, stop: { string: 6, fret: 0 } }] },
    { kind: "notes", notes: [{ midi: 28, stop: { string: 4, fret: 0 } }] },
  ]);
  expect(state(editor).page.score.parts[1]?.staves[0]?.bars[1]?.clef).toBe("bassOctaveDown");

  editor.clearRange();
  await editor.perform({ do: "goto", bar: 1 });
  const repeat = { kind: "alternate", start: 1, first: 2, second: 3, last: 3 } as const;
  const draft = editor.beginRepeat(state(editor), "repeatStart", placed);
  if (!draft) throw new Error("Missing mixed-score repeat draft.");
  expect(await editor.applyRepeat(draft, repeat, placed)).toEqual({ kind: "applied" });
  expect(editor.finishRepeat(draft)).toBe(true);
  expect(state(editor).page.score.repeatSections).toEqual([repeat]);
  expect(editor.structureAvailable()).toBe(false);
  await editor.perform({ do: "undo" });
  expect(editor.structureAvailable()).toBe(true);
});
