import type { Cell, WrittenValue } from "../src/contract.ts";
import { GUITAR, note, notes, rest, scoreWindow, space, value } from "./scores.ts";

export const triplet = { actual: 3, normal: 2 };

// One unit is 1/384 of a quarter. These fixture lengths are independent of alphaTab.
export interface Duration {
  readonly value: WrittenValue;
  readonly units: number;
}

export const short = { value: value("hundredTwentyEighth"), units: 12 };
export const singleDotted = { value: value("hundredTwentyEighth", 1), units: 18 };
export const plainDotted128th = { value: value("hundredTwentyEighth", 2), units: 21 };
export const dottedTriplet = { value: value("hundredTwentyEighth", 2, triplet), units: 14 };
export const dottedEighth = { value: value("eighth", 1), units: 288 };
export const eighth = { value: value("eighth"), units: 192 };
export const sixteenth = { value: value("sixteenth"), units: 96 };
export const thirtySecond = { value: value("thirtySecond"), units: 48 };
const sixtyFourth = { value: value("sixtyFourth"), units: 24 };
const quarter = { value: value("quarter"), units: 384 };

interface Passage {
  readonly duration: Duration;
  readonly count?: number;
  readonly restAt?: number;
  readonly empty?: true;
}

/** The reduced rational strings used in the score projection. */
function onsetOf(units: number): string {
  let numerator = units;
  let denominator = 384;
  while (denominator !== 0) [numerator, denominator] = [denominator, numerator % denominator];
  return numerator === 384 ? String(units / 384) : `${units / numerator}/${384 / numerator}`;
}

function line(name: string, passages: readonly Passage[], landmark: string): Cell[] {
  let units = 0;
  const cells: Cell[] = [];
  for (const { duration, count = 1, restAt, empty } of passages) {
    for (let index = 0; index < count; index++) {
      const onset = onsetOf(units);
      if (empty) {
        cells.push(space(onset, duration.value));
      } else {
        const event = `${name}-${cells.length}`;
        cells.push(
          index === restAt
            ? rest(event, onset, duration.value)
            : notes(event, onset, duration.value, note(`${event}-note`, "E5", { string: 1, fret: 0 })),
        );
      }
      units += duration.units;
    }
  }
  if (onsetOf(units) !== landmark) throw new Error(`Fixture ${name} ends at ${onsetOf(units)}, expected ${landmark}.`);
  return [...cells, ...endLine(name, landmark)];
}

function endLine(name: string, landmark: string, tail?: readonly Cell[]): readonly Cell[] {
  const event = `${name}-landmark`;
  const tone =
    name === "written"
      ? note(`${event}-note`, "G5", { string: 1, fret: 3 })
      : note(`${event}-note`, "C5", { string: 2, fret: 1 });
  const attack = notes(event, landmark, value(landmark === "1" ? "half" : "eighth"), tone);
  return landmark === "1" ? [attack, ...(tail ?? [rest(`${name}-last`, "3", quarter.value)])] : [attack];
}

function pairedStaves(session: string, written: readonly Cell[], reference: readonly Cell[]) {
  const sketch = (name: string, cells: readonly Cell[]) =>
    scoreWindow(GUITAR, [{ name, clef: "trebleOctaveDown", key: 0, bars: [[cells]] }]);
  const first = sketch("written", written);
  const second = sketch("reference", reference);
  return { ...first, session, parts: [...first.parts, ...second.parts.map((part) => ({ ...part, part: "p2" }))] };
}

/** Two guitars end their different subdivisions on the same written landmark. */
export function rhythmPair(session: string, written: readonly Passage[], landmark: "1" | "7/2" = "1") {
  const reference = landmark === "1" ? [{ duration: quarter }] : [{ duration: short, count: 112 }];
  return pairedStaves(session, line("written", written, landmark), line("reference", reference, landmark));
}

/** Allows explicit fractions off the 1/384-quarter fixture grid. */
export function quarterLandmark(session: string, prefix: readonly Cell[], tail?: readonly Cell[]) {
  return pairedStaves(
    session,
    [...prefix, ...endLine("written", "1", tail)],
    line("reference", [{ duration: quarter }], "1"),
  );
}

const empty = (duration: Duration): Passage => ({ duration, empty: true });

/** Shortening a quarter leaves ordinary spaces and the exact written remainder. */
export const gappedRhythms = (
  [
    [7.5, "127/128", 0, [eighth, sixteenth, thirtySecond, sixtyFourth], 3, 4, 1],
    [2.5, "383/384", 1, [eighth, sixteenth, thirtySecond, short], 1, 12, 1],
    [27.5, "373/384", 2, [eighth, sixteenth, sixtyFourth, short], 11, 12, 11],
    [22.5, "125/128", 3, [eighth, sixteenth, sixtyFourth], 9, 4, 3],
    [17.5, "377/384", 4, [eighth, sixteenth, short], 7, 12, 7],
    [12.5, "379/384", 5, [eighth, sixteenth], 5, 12, 5],
  ] as const
).map(([ticks, onset, triplets, ordinary, units, actual, normal]) => ({
  ticks,
  onset,
  score: rhythmPair(`shortening with a ${ticks}-tick spacer`, [
    { duration: plainDotted128th },
    { duration: dottedTriplet, count: triplets },
    ...ordinary.map(empty),
    empty({ value: value("hundredTwentyEighth", 0, { actual, normal }), units }),
  ]),
}));

export const mixedRhythm = rhythmPair("mixed triplet", [
  { duration: dottedTriplet, count: 3 },
  { duration: singleDotted },
  // The 64th and 128th together fill a separate mixed-length 3:2 group.
  { duration: { value: value("sixtyFourth", 0, triplet), units: 16 } },
  { duration: { value: value("hundredTwentyEighth", 0, triplet), units: 8 } },
  { duration: { value: value("eighth"), units: 192 }, restAt: 0 },
  { duration: { value: value("sixteenth"), units: 96 } },
  { duration: short },
]);

export const denseRhythm = rhythmPair("dense triplets", [{ duration: dottedTriplet, count: 96 }], "7/2");
