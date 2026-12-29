import type { Bend, Cell } from "../src/index.ts";
import { GUITAR, note, notes, pitch, scoreWindow, space, value } from "./scores.ts";

export const rise = [
  [0, 0],
  [50, 4],
  [100, 4],
] as const satisfies Bend;
export const earlyPeak = [
  [0, 0],
  [25, 4],
  [75, 2],
  [100, 0],
] as const satisfies Bend;
export const latePeak = [
  [0, 0],
  [45, 4],
  [75, 2],
  [100, 0],
] as const satisfies Bend;
export const release = [
  [0, 4],
  [25, 2],
  [75, 2],
  [100, 0],
] as const satisfies Bend;

const quarter = value("quarter");
const fretted = (name: string, written: string, sounding: string, midi: number, string: number, fret: number) => ({
  ...note(name, written, { string, fret }),
  sounding: pitch(sounding),
  midi,
});

export const first = fretted("first", "G5", "G4", 67, 1, 3);
export const sibling = fretted("sibling", "G5", "G4", 67, 2, 8);
export const lowerVoice = fretted("lowerVoice", "Eb5", "D#4", 63, 3, 8);
export const next = fretted("next", "A5", "A4", 69, 1, 5);
export const edge = fretted("edge", "F5", "F4", 65, 1, 1);

export function bendScore(curve?: Bend, includeFirst = true, includeSecond = true) {
  const attack = curve ? { ...first, bend: curve } : first;
  const lower = curve ? { ...lowerVoice, bend: release } : lowerVoice;
  const last = curve ? { ...edge, bend: rise } : edge;
  const twoBars: readonly (readonly Cell[])[][] = [
    [
      [notes("chord", "0", quarter, attack, sibling), notes("next", "1", quarter, next), space("2", value("half"))],
      [notes("lower", "0", value("whole"), lower)],
    ],
    [[space("0", value("half", 1)), notes("last", "3", quarter, last)], []],
  ];
  return scoreWindow(
    GUITAR,
    [
      {
        name: "guitar",
        clef: "trebleOctaveDown",
        key: 0,
        bars: twoBars.filter((_, index) => (index === 0 ? includeFirst : includeSecond)),
      },
    ],
    { first: includeFirst ? 16 : 17, measureCount: 20 },
  );
}
