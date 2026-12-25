import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test } from "vitest";
import { currentCell, currentStop, Editor } from "../src/editor/editor.ts";
import type { PlaybackState } from "../src/playback/player.ts";
import { Inspector, inspectorFacts } from "../src/workspace/Inspector.tsx";
import { barOverview, playingBar } from "../src/workspace/overview.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort | undefined;
afterEach(() => {
  rust?.end();
  rust = undefined;
});

function withEditor(makePlayer?: ConstructorParameters<typeof Editor>[1]) {
  const port = startRust();
  rust = port;
  const submitted: Parameters<RustPort["submit"]>[0][] = [];
  const editor = new Editor(
    {
      ...port,
      preview: async () => {
        throw new Error("This test never requests audio");
      },
      submit: (intent, page) => {
        submitted.push(intent);
        return port.submit(intent, page);
      },
    },
    makePlayer,
  );
  const state = () => {
    const current = editor.state();
    if (!current) throw new Error("Open an example first");
    return current;
  };
  return { editor, state, submitted };
}

test("the 256-bar example maps written pitches and explicit rests in the current window", async () => {
  const { editor, state, submitted } = withEditor();
  await editor.open("longGuitar");
  const original = state().page.score;
  const first = barOverview(original);
  expect(first).toHaveLength(1);
  expect(first[0]?.bars.map(({ number }) => number)).toEqual(Array.from({ length: 16 }, (_, index) => index + 1));
  expect(first[0]?.bars.slice(0, 4).map(({ pitches }) => pitches)).toEqual([6, 5, 6, 4]);
  expect(first[0]?.bars.slice(0, 4).map(({ rests }) => rests)).toEqual([1, 0, 0, 0]);
  expect(original.measureCount).toBe(256);
  const atFirstBeat = inspectorFacts(state());
  expect(atFirstBeat).toMatchObject({ content: "No note selected", note: null });
  expect(atFirstBeat.tuning?.strings[5]?.markers).toEqual([{ note: expect.any(String), fret: 3, selected: false }]);

  await editor.perform({ do: "goto", bar: 4 });
  expect(currentStop(state()).number).toBe(4);
  expect(state().page.caret).toBe(0);
  expect(inspectorFacts(state())).toMatchObject({ bar: 4, beat: "1", meter: "4/4", first: 1, last: 16, total: 256 });
  expect(state().page.score.revision).toBe(original.revision);
  expect(submitted).toEqual([]);

  await editor.perform({ do: "goto", bar: 17 });
  const next = barOverview(state().page.score);
  expect(next[0]?.bars.map(({ number }) => number)).toEqual(Array.from({ length: 16 }, (_, index) => index + 9));
  expect(next[0]?.bars.find(({ number }) => number === 17)).toMatchObject({ pitches: 6, rests: 1 });
  expect(submitted).toEqual([]);
});

test("blank time contributes no events to the bar map", async () => {
  const { editor, state } = withEditor();
  await editor.open("guitar");
  const [guitar] = barOverview(state().page.score);
  expect(guitar?.bars).toHaveLength(8);
  expect(guitar?.bars.map(({ pitches, percussion, rests }) => [pitches, percussion, rests])).toEqual(
    Array.from({ length: 8 }, () => [0, 0, 0]),
  );
});

test("an unmetered bar does not inherit the previous bar's meter in the inspector", async () => {
  const { editor, state } = withEditor();
  await editor.open("guitar");
  await editor.perform({ do: "goto", bar: 2 });
  const current = state();
  const score = {
    ...current.page.score,
    measures: current.page.score.measures.map((bar) => (bar.number === 2 ? { ...bar, meter: null } : bar)),
  };
  expect(inspectorFacts({ ...current, page: { ...current.page, score } }).meter).toBe("Unmetered");
});

test("a piano is one track with the notes from both staves", async () => {
  const { editor, state } = withEditor();
  await editor.open("piano");
  const { score } = state().page;
  const tracks = barOverview(score);
  expect(score.parts[0]?.staves).toHaveLength(2);
  expect(tracks).toHaveLength(1);
  expect(tracks[0]?.bars.map(({ pitches }) => pitches)).toEqual([5, 4, 0, 0]);
});

test("the bar map distinguishes an explicit rest from an empty bar", async () => {
  const { editor, state } = withEditor();
  await editor.open("guitar");
  await editor.perform({ do: "rest" });
  const [track] = barOverview(state().page.score);
  expect(track?.bars[0]).toMatchObject({ pitches: 0, percussion: 0, rests: 1 });
  expect(track?.bars[1]).toMatchObject({ pitches: 0, percussion: 0, rests: 0 });
  await editor.perform({ do: "goto", bar: 1 });
  expect(inspectorFacts(state())).toMatchObject({ content: "Rest", rhythm: "Quarter", note: null });
});

test("instrument details are live through open, edit and move-to-string gestures", async () => {
  const { editor, state } = withEditor();
  await editor.open("guitar");
  const blank = inspectorFacts(state());
  expect(blank).toMatchObject({
    instrumentLabel: "Guitar",
    staffNumber: 1,
    voice: 1,
    notation: "TAB",
    content: "Empty",
    note: null,
    tuning: { capo: 0, highestFret: 22 },
  });
  expect(blank.tuning?.strings.map(({ pitch }) => pitch)).toEqual(["E4", "B3", "G3", "D3", "A2", "E2"]);
  expect(blank.tuning?.strings[0]).toEqual({ string: 1, pitch: "E4", selected: true, markers: [] });

  await editor.perform({ do: "digit", digit: 0 });
  const open = inspectorFacts(state());
  expect(open.note?.stop).toEqual({ string: 1, fret: 0 });
  expect(open.tuning?.strings[0]?.markers).toEqual([{ note: open.note?.note, fret: 0, selected: true }]);
  await editor.perform({ do: "digit", digit: 2 });
  await editor.perform({ do: "confirm" });
  await editor.perform({ do: "string", by: 1 });
  const moved = inspectorFacts(state());
  expect(moved.note).toMatchObject({
    note: open.note?.note,
    written: { step: "F", octave: 5, alteration: 1 },
    sounding: { step: "F", octave: 4, alteration: 1 },
    stop: { string: 2, fret: 7 },
  });
  expect(moved.tuning?.strings[0]).toMatchObject({ selected: false, markers: [] });
  expect(moved.tuning?.strings[1]).toMatchObject({
    selected: true,
    markers: [{ note: moved.note?.note, fret: 7, selected: true }],
  });
  await editor.perform({ do: "undo" });
  expect(inspectorFacts(state()).note?.stop).toEqual({ string: 1, fret: 2 });
  await editor.perform({ do: "redo" });
  expect(inspectorFacts(state()).note?.stop).toEqual({ string: 2, fret: 7 });
});

test("the staff highlights the selected chord tone's string and TAB highlights its caret", async () => {
  const { editor, state, submitted } = withEditor();
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 0 });
  await editor.perform({ do: "line", by: -1 });
  await editor.perform({ do: "digit", digit: 0 });
  await editor.perform({ do: "digit", digit: 2 });
  await editor.perform({ do: "confirm" });
  await editor.perform({ do: "undo" });

  const chord = currentCell(state());
  if (chord.kind !== "notes") throw new Error("Expected an open string chord");
  const high = chord.notes.find((note) => note.stop?.string === 1);
  const low = chord.notes.find((note) => note.stop?.string === 2);
  if (!high || !low) throw new Error("Expected both open strings in the chord");
  expect(high).toMatchObject({ midi: 64, stop: { string: 1, fret: 0 } });
  expect(low).toMatchObject({ midi: 59, stop: { string: 2, fret: 0 } });
  expect(state().page).toMatchObject({ canUndo: true, canRedo: true });
  const revision = state().page.score.revision;
  const priorSubmissions = submitted.length;

  const inspection = () => inspectorFacts(state());
  const highlighted = () =>
    inspection()
      .tuning?.strings.filter(({ selected }) => selected)
      .map(({ string }) => string);
  const markup = () => renderToStaticMarkup(createElement(Inspector, { state: state() }));
  const moveThree = async (direction: -1 | 1) => {
    for (let step = 0; step < 3; step += 1) await editor.perform({ do: "line", by: direction });
  };

  expect(highlighted()).toEqual([2]);
  expect(markup()).toContain(", caret string");
  await editor.perform({ do: "view", view: "staff" });
  await moveThree(1);
  expect(state().string).toBe(2);
  expect(inspection().note).toEqual(high);
  expect(highlighted()).toEqual([1]);
  expect(
    inspection()
      .tuning?.strings.slice(0, 2)
      .map(({ markers }) => markers),
  ).toEqual([[{ note: high.note, fret: 0, selected: true }], [{ note: low.note, fret: 0, selected: false }]]);
  expect(markup()).toContain(", selected note’s string");
  expect(markup()).not.toContain(", caret string");

  await moveThree(-1);
  expect(inspection().note).toEqual(low);
  expect(highlighted()).toEqual([2]);
  await moveThree(1);
  await editor.perform({ do: "view", view: "tab" });
  expect(inspection().note).toEqual(high);
  expect(highlighted()).toEqual([1]);
  expect(currentCell(state())).toEqual(chord);

  await editor.perform({ do: "view", view: "staff" });
  await editor.perform({ do: "goto", bar: 2 });
  expect(inspection()).toMatchObject({ content: "Empty", note: null });
  expect(highlighted()).toEqual([]);
  expect(markup()).not.toMatch(/caret string|selected note’s string/);
  await editor.perform({ do: "view", view: "tab" });
  expect(inspection()).toMatchObject({ content: "Empty", note: null });
  expect(highlighted()).toEqual([1]);
  expect(markup()).toContain(", caret string");
  expect(state().page).toMatchObject({ canUndo: true, canRedo: true, score: { revision } });
  expect(submitted).toHaveLength(priorSubmissions);
});

test("an explicit bar jump commits pending fret input once before moving", async () => {
  const { editor, state, submitted } = withEditor();
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 2 });
  expect(state().typed).toBe("2");
  await editor.perform({ do: "goto", bar: 4 });
  expect(submitted).toHaveLength(1);
  expect(submitted[0]?.action).toMatchObject({
    do: "edit",
    edits: [{ do: "insertFret", stop: { string: 1, fret: 2 } }],
  });
  expect(inspectorFacts(state())).toMatchObject({ bar: 4, content: "Empty" });
  expect(barOverview(state().page.score)[0]?.bars.map(({ pitches }) => pitches)).toEqual([1, 0, 0, 0, 0, 0, 0, 0]);
});

test("nonfretted examples expose their own written and sounding facts", async () => {
  const { editor, state } = withEditor();
  await editor.open("clarinet");
  expect(inspectorFacts(state())).toMatchObject({
    instrumentLabel: "Clarinet in B♭",
    tuning: null,
    notation: "Treble",
    note: {
      written: { step: "C", alteration: 0, octave: 4 },
      sounding: { step: "B", alteration: -1, octave: 3 },
      stop: null,
    },
  });
  expect(inspectorFacts({ ...state(), score: "imported" }).instrumentLabel).toBe("Pitched instrument");
  await editor.perform({ do: "goto", bar: 4 });
  expect(inspectorFacts(state())).toMatchObject({ content: "Empty", note: null, caretPitch: expect.any(String) });

  await editor.open("percussion");
  const facts = inspectorFacts(state());
  expect(facts).toMatchObject({
    instrumentLabel: "Drums",
    notation: "Percussion",
    tuning: null,
    note: { percussion: "Hi-hat", written: null, sounding: null, stop: null },
  });
  expect(facts.caretPitch).toBeUndefined();
  expect(barOverview(state().page.score)[0]?.bars.map(({ pitches, percussion }) => [pitches, percussion])).toEqual([
    [0, 13],
    [0, 0],
    [0, 0],
    [0, 0],
  ]);
});

test("the string schematic preserves separate selected and unselected stops that share a string", async () => {
  const { editor, state } = withEditor();
  await editor.open("longGuitar");
  for (let index = 0; index < 4; index += 1) {
    await editor.perform({ do: "time", by: 1 });
  }
  const current = state();
  const cell = currentCell(current);
  const [open, other] = cell.kind === "notes" ? cell.notes : [];
  if (!open?.stop || !other?.stop) throw new Error("Expected two guitar chord tones on the third beat");
  const { measure } = currentStop(current);

  // The checked editor rejects a new duplicate. Model the projected diagnostic case from an imported score.
  const projected = {
    ...current.page.score,
    parts: current.page.score.parts.map((part) => ({
      ...part,
      staves: part.staves.map((staff) => ({
        ...staff,
        bars: staff.bars.map((bar) => ({
          ...bar,
          voices: bar.voices.map((voice) => ({
            ...voice,
            cells: voice.cells.map((candidate) =>
              staff.staff === current.page.staff &&
              bar.measure === measure &&
              voice.voice === current.page.voice &&
              candidate === cell
                ? { ...cell, notes: [open, { ...other, stop: { string: 2, fret: 3 } }] }
                : candidate,
            ),
          })),
        })),
      })),
    })),
  };
  const duplicate = { ...current, page: { ...current.page, score: projected }, string: 2, selected: other.note };
  const facts = inspectorFacts(duplicate);
  expect(facts.tuning?.strings[1]).toMatchObject({
    pitch: "B3",
    selected: true,
    markers: [
      { note: open.note, fret: 0, selected: false },
      { note: other.note, fret: 3, selected: true },
    ],
  });
  expect(facts.tuning?.strings[0]?.markers).toEqual([]);
  expect(facts.note?.note).toBe(other.note);
  expect(barOverview(projected)[0]?.bars[0]?.pitches).toBe(6);
});

test("written playback bars can leave the projection without moving or editing the caret", async () => {
  let advance: ((playback: PlaybackState) => void) | undefined;
  const { editor, state, submitted } = withEditor((_prepare, changed) => ({
    play: async () => {
      advance = changed;
    },
    dispose: () => {},
  }));
  await editor.open("longGuitar");
  await editor.perform({ do: "goto", bar: 2 });
  await editor.play();

  const before = state();
  advance?.({ phase: "playing", bar: 3, progress: 0.25, message: null });
  expect(playingBar(editor.playback())).toBe(3);
  expect(inspectorFacts(state()).bar).toBe(2);

  advance?.({ phase: "playing", bar: 17, progress: 0.5, message: null });
  expect(playingBar(editor.playback())).toBe(17);
  expect(barOverview(state().page.score)[0]?.bars.some(({ number }) => number === 17)).toBe(false);
  expect(state()).toBe(before);
  expect(submitted).toEqual([]);

  editor.stopPlayback();
  expect(playingBar(editor.playback())).toBeNull();
});
