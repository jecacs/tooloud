import type {
  BarView,
  Cell,
  Clef,
  Exact,
  Instrument,
  NoteBase,
  NoteView,
  Pitch,
  ScoreWindow,
  Stop,
  WrittenValue,
} from "../src/contract.ts";

/** Reads "F#5", "Bb3", "E##4" or "C4". Only the tests write pitches this way. */
export function pitch(text: string): Pitch {
  const [, step, signs, octave] = /^([A-G])(#{0,2}|b{0,2})(-?\d+)$/.exec(text) ?? [];
  if (!step || signs === undefined || !octave) throw new Error(`${text} is no pitch.`);
  return {
    step: step as Pitch["step"],
    alteration: signs.startsWith("b") ? -signs.length : signs.length,
    octave: Number(octave),
  };
}

export function value(base: NoteBase, dots = 0, tuplet: WrittenValue["tuplet"] = null): WrittenValue {
  return { base, dots, tuplet };
}

export function note(name: string, written: string | null, stop: Stop | null = null): NoteView {
  return {
    note: name,
    written: written === null ? null : pitch(written),
    sounding: null,
    midi: null,
    stop,
    percussion: null,
    diagnostics: [],
  };
}

export function drum(name: string, sound: string, midi: number | null): NoteView {
  return { ...note(name, null), percussion: sound, midi };
}

export function notes(event: string, onset: Exact, length: WrittenValue, ...tones: NoteView[]): Cell {
  return { kind: "notes", event, onset, value: length, notes: tones };
}

export function rest(event: string, onset: Exact, length: WrittenValue): Cell {
  return { kind: "rest", event, onset, value: length };
}

export function space(onset: Exact, length: WrittenValue): Cell {
  return { kind: "space", onset, value: length };
}

/** Empty time of a 4/4 bar, cut the way Rust cuts it. */
export function blank(): Cell[] {
  return ["0", "1", "2", "3"].map((onset) => space(onset, value("quarter")));
}

/** A 4/4 bar in which a 32nd on string 1 and an empty 32nd take turns, sixteen times. */
export function alternating({ fret, written }: { readonly fret: number; readonly written: string }): Cell[] {
  const length = value("thirtySecond");
  return Array.from({ length: 32 }, (_, index) => {
    const onset = `${index}/8`;
    return index % 2 === 0
      ? notes(`e${index}`, onset, length, note(`n${index}`, written, { string: 1, fret }))
      : space(onset, length);
  });
}

export const GUITAR = {
  kind: "fretted",
  strings: [
    { string: 1, open: pitch("E4"), midi: 64 },
    { string: 2, open: pitch("B3"), midi: 59 },
    { string: 3, open: pitch("G3"), midi: 55 },
    { string: 4, open: pitch("D3"), midi: 50 },
    { string: 5, open: pitch("A2"), midi: 45 },
    { string: 6, open: pitch("E2"), midi: 40 },
  ],
  capo: 0,
  highestFret: 22,
} satisfies Instrument;

export interface StaffSketch {
  readonly name: string;
  readonly clef: Clef;
  readonly key: number;
  /** By bar, then by voice, the cells. */
  readonly bars: readonly (readonly (readonly Cell[])[])[];
}

/** A window of one part in 4/4. */
export function scoreWindow(
  instrument: Instrument,
  staves: readonly StaffSketch[],
  { first = 1, measureCount = staves[0]?.bars.length ?? 0 } = {},
): ScoreWindow {
  const count = staves[0]?.bars.length ?? 0;
  const measures = Array.from({ length: count }, (_, index) => ({
    measure: `m${first + index}`,
    number: first + index,
    meter: { beats: 4, unit: 4 },
  }));
  return {
    session: "s1",
    revision: "1",
    measureCount,
    measures,
    parts: [
      {
        part: "p1",
        instrument,
        staves: staves.map((staff) => ({
          staff: staff.name,
          bars: staff.bars.map(
            (voices, index): BarView => ({
              measure: `m${first + index}`,
              clef: staff.clef,
              writtenKey: staff.key,
              ladder: [],
              voices: voices.map((cells, voice) => ({ voice: voice + 1, cells })),
            }),
          ),
        })),
      },
    ],
  };
}

/** A guitar in G major with one voice. */
export function guitar(...bars: readonly (readonly Cell[])[]): ScoreWindow {
  return scoreWindow(GUITAR, [
    { name: "guitar", clef: "trebleOctaveDown", key: 1, bars: bars.map((cells) => [cells]) },
  ]);
}

/** The music of a long guitar score. Its five kinds of bars never fall into step with the systems. */
export function manyBars(count: number): Cell[][] {
  const [eighth, quarter, half, whole] = [value("eighth"), value("quarter"), value("half"), value("whole")];
  return Array.from({ length: count }, (_, index): Cell[] => {
    const bar = index + 1;
    const tone = (name: string, written: string, string: number, fret: number) =>
      note(`${bar}${name}`, written, { string, fret });
    const played = (onset: Exact, length: WrittenValue, ...tones: NoteView[]) =>
      notes(`${bar} at ${onset}`, onset, length, ...tones);
    switch (index % 5) {
      case 0:
        return [
          played("0", eighth, tone("a", "G3", 6, 3)),
          played("1/2", eighth, tone("b", "B3", 5, 2)),
          played("1", eighth, tone("c", "D4", 4, 0)),
          played("3/2", eighth, tone("d", "G4", 3, 0)),
          played("2", quarter, tone("e", "B4", 2, 0), tone("f", "G5", 1, 3)),
          rest(`${bar} at 3`, "3", quarter),
        ];
      case 1:
        return [
          played("0", quarter, tone("a", "C4", 5, 3)),
          played("1", quarter, tone("b", "F5", 1, 1)),
          played("2", half, tone("c", "C5", 2, 1), tone("d", "D5", 2, 3), tone("e", "E5", 1, 0)),
        ];
      case 2:
        return [played("0", quarter, tone("a", "F#5", 2, 7)), space("1", quarter), space("2", half)];
      case 3:
        return blank();
      default:
        return [played("0", whole, tone("a", "E3", 6, 0))];
    }
  });
}
