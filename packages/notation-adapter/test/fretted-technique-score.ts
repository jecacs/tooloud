import type { NoteView } from "../src/contract.ts";
import { GUITAR, note, notes, pitch, rest, scoreWindow, space, value } from "./scores.ts";

const quarter = value("quarter");

export const natural = {
  ...note("natural", "B5", { string: 1, fret: 7 }),
  sounding: pitch("B4"),
  midi: 71,
  articulation: "naturalHarmonic",
  harmonic: { key: 83, touch: 7 },
} satisfies NoteView;

export const artificial = {
  ...note("artificial", "A5", { string: 2, fret: 10 }),
  sounding: pitch("A4"),
  midi: 69,
  articulation: "artificialHarmonic",
  harmonic: { key: 81, touch: 22 },
} satisfies NoteView;

export const ghost = {
  ...note("ghost", "B5", { string: 2, fret: 12 }),
  sounding: pitch("B4"),
  midi: 71,
  articulation: "ghost",
} satisfies NoteView;

export const plain = {
  ...note("plain", "B5", { string: 1, fret: 7 }),
  sounding: pitch("B4"),
  midi: 71,
} satisfies NoteView;

export const picking = [
  {
    ...note("eighth strokes", "D4", { string: 4, fret: 0 }),
    sounding: pitch("D3"),
    midi: 50,
    articulation: "tremoloEighth",
  },
  {
    ...note("sixteenth strokes", "E4", { string: 5, fret: 7 }),
    sounding: pitch("E3"),
    midi: 52,
    articulation: "tremoloSixteenth",
  },
  {
    ...note("thirty-second strokes", "E3", { string: 6, fret: 0 }),
    sounding: pitch("E2"),
    midi: 40,
    articulation: "tremoloThirtySecond",
  },
] as const satisfies readonly NoteView[];

export const markedLabels = [
  [natural.note, "<7>", "upper"],
  [ghost.note, "(12)", "upper"],
  [artificial.note, "10<22>", "lower"],
  [plain.note, "7", "lower"],
  [picking[0].note, "0/", "upper"],
  [picking[1].note, "7//", "upper"],
  [picking[2].note, "0///", "lower"],
] as const;

export function techniqueScore() {
  const score = scoreWindow(GUITAR, [
    {
      name: "guitar",
      clef: "trebleOctaveDown",
      key: 1,
      bars: [
        [
          [
            notes("upper", "0", quarter, natural, ghost, picking[0], picking[1]),
            rest("rest", "1", quarter),
            space("2", value("half")),
          ],
          [
            notes("lower", "0", quarter, artificial, plain, picking[2]),
            notes("next", "1", quarter, note("next", "F5", { string: 1, fret: 1 })),
            space("2", value("half")),
          ],
        ],
      ],
    },
  ]);
  return {
    ...score,
    parts: score.parts.map((part) => ({
      ...part,
      staves: part.staves.map((staff) => ({
        ...staff,
        bars: staff.bars.map((bar) => ({
          ...bar,
          voices: bar.voices.map(({ voice, ...lane }) => ({ ...lane, voice: voice === 1 ? 1 : 4 })),
        })),
      })),
    })),
  };
}
