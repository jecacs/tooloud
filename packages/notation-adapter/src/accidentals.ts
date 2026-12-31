import { model } from "@coderline/alphatab/core";
import type { Pitch } from "./contract.ts";
import type { Drawing, DrawnBar } from "./model.ts";
import { compare, type Fraction, fraction } from "./written-time.ts";

const SIGNS: Readonly<Record<number, model.AccidentalType | undefined>> = {
  [-2]: model.AccidentalType.DoubleFlat,
  [-1]: model.AccidentalType.Flat,
  0: model.AccidentalType.Natural,
  1: model.AccidentalType.Sharp,
  2: model.AccidentalType.DoubleSharp,
};

interface Attack {
  readonly note: model.Note;
  readonly onset: Fraction;
  readonly voice: number;
  readonly pitch: Pitch;
}

type BarSigns = ReadonlyMap<model.Note, model.AccidentalType>;

/** Plans only positions shared by voices. AlphaTab still owns the other signs and all staff geometry. */
export function planAccidentals(drawing: Drawing): ReadonlyMap<model.Bar, BarSigns> {
  const planned = new Map<model.Bar, BarSigns>();
  for (const [bar, drawn] of drawing.bars) {
    if (drawn.bar.voices.length < 2) continue;
    const barSigns = new Map<model.Note, model.AccidentalType>();
    for (const attacks of writtenPositions(drawn, drawing.notes).values()) {
      const first = attacks[0];
      if (!first || !attacks.some(({ voice }) => voice !== first.voice)) continue;
      const key = drawn.bar.writtenKey;
      const letters = key < 0 ? "BEADGCF" : "FCGDAEB";
      const inKey = letters.slice(0, Math.abs(key)).includes(first.pitch.step);
      planPosition(attacks, inKey ? Math.sign(key) : 0, barSigns);
    }
    if (barSigns.size) planned.set(bar, barSigns);
  }
  return planned;
}

function writtenPositions({ bar, beats }: DrawnBar, notes: Drawing["notes"]): Map<string, Attack[]> {
  const positions = new Map<string, Attack[]>();
  for (const [lane, { voice, cells }] of bar.voices.entries()) {
    for (const [index, cell] of cells.entries()) {
      const beat = beats[lane]?.[index];
      if (cell.kind !== "notes" || !beat) continue;
      const onset = fraction(cell.onset);
      for (const note of beat.notes) {
        const pitch = notes.get(note)?.view.written;
        if (!pitch || note.isPercussion) continue;
        const key = `${pitch.step}${pitch.octave}`;
        const attack = { note, onset, voice, pitch };
        const position = positions.get(key);
        if (position) position.push(attack);
        else positions.set(key, [attack]);
      }
    }
  }
  return positions;
}

function planPosition(attacks: Attack[], keyAlteration: number, planned: Map<model.Note, model.AccidentalType>): void {
  // Stable sort keeps the source-order owner of a sign at an exact unison.
  attacks.sort((a, b) => {
    const order = compare(a.onset, b.onset);
    return order < 0n ? -1 : order > 0n ? 1 : 0;
  });
  let previous: number | undefined = keyAlteration;
  for (let start = 0; start < attacks.length; ) {
    const first = attacks[start];
    if (!first) break;
    let end = start + 1;
    for (let next = attacks[end]; next && compare(first.onset, next.onset) === 0n; next = attacks[end]) {
      end += 1;
    }
    const simultaneous = attacks.slice(start, end);
    const alteration = first.pitch.alteration;
    if (simultaneous.some(({ pitch }) => pitch.alteration !== alteration)) {
      // Let the renderer draw the conflict. The next clear onset restates the pitch.
      previous = undefined;
    } else {
      for (const [index, { note }] of simultaneous.entries()) {
        const sign = index === 0 && alteration !== previous ? SIGNS[alteration] : model.AccidentalType.None;
        if (sign !== undefined) planned.set(note, sign);
      }
      previous = alteration;
    }
    start = end;
  }
}
