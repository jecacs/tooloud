import type { Instrument, NoteView, Pitch } from "./contract.ts";

type Fretted = Extract<Instrument, { kind: "fretted" }>;

const STEPS = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 } as const;

function pitchNumber({ step, octave, alteration }: Pitch): number {
  return (octave + 1) * 12 + STEPS[step] + alteration;
}

export function validPitchSpelling(pitch: Pitch | null): boolean {
  if (
    !pitch ||
    typeof pitch.step !== "string" ||
    !Object.hasOwn(STEPS, pitch.step) ||
    !Number.isInteger(pitch.octave) ||
    !Number.isInteger(pitch.alteration) ||
    Math.abs(pitch.alteration) > 2
  )
    return false;
  const number = pitchNumber(pitch);
  return number >= 0 && number <= 127;
}

/** Projected sounding pitch must agree with the physical stop, independently of staff spelling. */
export function playableStop(note: NoteView, instrument: Fretted) {
  const { stop, midi, written, sounding, percussion } = note;
  const { capo, highestFret, strings } = instrument;
  if (
    !stop ||
    !written ||
    !sounding ||
    percussion !== null ||
    midi === null ||
    ![stop.string, stop.fret, midi, capo, highestFret].every(Number.isInteger) ||
    stop.string < 1 ||
    stop.fret < 0 ||
    midi < 0 ||
    midi > 127 ||
    capo < 0 ||
    stop.fret + capo > highestFret ||
    !Array.isArray(strings)
  )
    return;
  const wire = strings[stop.string - 1];
  if (
    wire?.string !== stop.string ||
    !Number.isInteger(wire.midi) ||
    wire.midi < 0 ||
    wire.midi > 127 ||
    wire.midi + capo + stop.fret !== midi ||
    pitchNumber(sounding) !== midi
  )
    return;
  return { string: stop.string, fret: stop.fret, midi };
}
