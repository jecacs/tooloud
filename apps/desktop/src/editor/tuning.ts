import type { Clef, Instrument, Pitch } from "@too-loud/notation-adapter";

export const ELECTRIC_HIGHEST_FRET = 24;
export const MAX_RETUNE_CHOICES = 256;

/** The visible profile. Rust checks the complete instrument before editing. */
export function editableElectricTuning(instrument: Instrument | undefined, clef: Clef) {
  return instrument?.kind === "fretted" &&
    instrument.electricGuitar === true &&
    instrument.capo === 0 &&
    (instrument.highestFret === 22 || instrument.highestFret === ELECTRIC_HIGHEST_FRET) &&
    instrument.strings.length >= 6 &&
    instrument.strings.length <= 9 &&
    clef === "trebleOctaveDown"
    ? instrument
    : null;
}

type FrettedInstrument = Extract<Instrument, { kind: "fretted" }>;

export function electricNeckChanged(before: Instrument | undefined, after: Instrument | undefined): boolean {
  const electric = (instrument: Instrument | undefined): instrument is FrettedInstrument =>
    instrument?.kind === "fretted" && instrument.electricGuitar === true;
  return (
    before !== after &&
    (electric(before) || electric(after)) &&
    (!electric(before) ||
      !electric(after) ||
      before.capo !== after.capo ||
      before.highestFret !== after.highestFret ||
      before.strings.length !== after.strings.length ||
      before.strings.some(({ string, open }, index) => {
        const next = after.strings[index];
        return !next || next.string !== string || !samePitch(open, next.open);
      }))
  );
}

const STEPS = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 } as const;
const SHARP = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"] as const;
const FLAT = ["C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B"] as const;
const STANDARD = ["E4", "B3", "G3", "D3", "A2", "E2", "B1", "F♯1", "C♯1"] as const;
const MAX_OPEN_MIDI = 91;

export type TuningPreset = "standard" | "dropD";
export type AccidentalStyle = "flats" | "sharps";

export function tuningAccidentalStyle(pitches: readonly (Pitch | undefined)[]): AccidentalStyle {
  const hasSharps = pitches.some((pitch) => pitch?.alteration === 1);
  const hasFlats = pitches.some((pitch) => pitch?.alteration === -1);
  return hasSharps && !hasFlats ? "sharps" : "flats";
}

export function presetTuning(strings: number, preset: TuningPreset): readonly string[] {
  const values = STANDARD.slice(0, strings);
  return preset === "dropD" && strings === 6 ? [...values.slice(0, 5), "D2"] : values;
}

export function currentTuningPreset(tuning: readonly Pitch[] | null): TuningPreset | "custom" {
  if (!tuning || tuning.length < 6 || tuning.length > STANDARD.length) return "custom";
  const matches = (preset: TuningPreset) =>
    presetTuning(tuning.length, preset).every((text, index) => {
      const proposed = parseOpenPitch(text);
      const current = tuning[index];
      return !!proposed && !!current && samePitch(proposed, current);
    });
  if (matches("standard")) return "standard";
  return tuning.length === 6 && matches("dropD") ? "dropD" : "custom";
}

export const samePitch = (a: Pitch, b: Pitch): boolean =>
  a.step === b.step && a.alteration === b.alteration && a.octave === b.octave;

export const sameTuning = (a: readonly Pitch[], b: readonly Pitch[]): boolean =>
  a.length === b.length && a.every((pitch, index) => !!b[index] && samePitch(pitch, b[index]));

const midi = ({ step, alteration, octave }: Pitch): number => (octave + 1) * 12 + STEPS[step] + alteration;

export function validPitch(pitch: Pitch | undefined, limit: "open" | "sounding"): pitch is Pitch {
  if (
    !pitch ||
    !Object.hasOwn(STEPS, pitch.step) ||
    !Number.isInteger(pitch.octave) ||
    !Number.isInteger(pitch.alteration) ||
    Math.abs(pitch.alteration) > (limit === "open" ? 1 : 2)
  )
    return false;
  const number = midi(pitch);
  return number >= 0 && number <= (limit === "open" ? MAX_OPEN_MIDI : 127);
}

export function parseOpenPitch(text: string): Pitch | undefined {
  const match = /^([A-Ga-g])([#♯b♭♮]?)(-?[0-9])$/u.exec(text.trim());
  if (!match) return;
  const name = match[1]?.toUpperCase() as Pitch["step"];
  const accidental = match[2];
  const alteration = accidental === "#" || accidental === "♯" ? 1 : accidental === "b" || accidental === "♭" ? -1 : 0;
  const pitch = { step: name, alteration, octave: Number(match[3]) };
  return validPitch(pitch, "open") ? pitch : undefined;
}

function namePitch(number: number, style: AccidentalStyle): string {
  const names = style === "flats" ? FLAT : SHARP;
  return `${names[number % 12]}${Math.floor(number / 12) - 1}`;
}

export function respellOpenPitch(pitch: Pitch, style: AccidentalStyle): string | undefined {
  return pitch.alteration === 0 ? undefined : namePitch(midi(pitch), style);
}

export function stepOpenPitch(
  pitch: Pitch,
  semitone: -1 | 1,
  style: AccidentalStyle = pitch.alteration < 0 || (pitch.alteration === 0 && semitone < 0) ? "flats" : "sharps",
): string | undefined {
  const next = midi(pitch) + semitone;
  if (next < 0 || next > MAX_OPEN_MIDI) return;
  return namePitch(next, style);
}
