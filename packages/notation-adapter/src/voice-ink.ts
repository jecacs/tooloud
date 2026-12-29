import { model } from "@coderline/alphatab/core";
import {
  type Exact,
  type Instrument,
  isStandardBass,
  type Name,
  type ScoreWindow,
  type VoiceFocus,
} from "./contract.ts";

export interface VoiceInk {
  readonly focus: VoiceFocus;
  readonly dim: model.Color;
  /** Identifies inactive effects belonging to a beat that also carries a staff-wide dynamic. */
  readonly sharedDynamic: model.Color;
}

const STANDARD_OPEN_STRINGS = [
  ["E", 4, 64],
  ["B", 3, 59],
  ["G", 3, 55],
  ["D", 3, 50],
  ["A", 2, 45],
  ["E", 2, 40],
] as const;

function hasSupportedTuning({ strings, electricGuitar }: Extract<Instrument, { kind: "fretted" }>): boolean {
  if (electricGuitar === true) return strings.length >= 6 && strings.length <= 9;
  if (strings.length !== STANDARD_OPEN_STRINGS.length) return false;

  // The projection carries open strings at the nut, even when the neck has a capo.
  return STANDARD_OPEN_STRINGS.every(([step, octave, midi], index) => {
    const entry = strings[index];
    return (
      entry?.string === index + 1 &&
      entry.open.step === step &&
      entry.open.octave === octave &&
      entry.open.alteration === 0 &&
      entry.midi === midi
    );
  });
}

export function voiceInkOf(score: ScoreWindow, focus: VoiceFocus | undefined): VoiceInk | undefined {
  if (!focus) return;
  const part = score.parts.find(({ staves }) => staves.some(({ staff }) => staff === focus.staff));
  const staff = part?.staves[0];
  const instrument = part?.instrument;
  if (!part || !staff || part.staves.length !== 1 || instrument?.kind !== "fretted") return;
  if (
    !isStandardBass(instrument) &&
    (!hasSupportedTuning(instrument) || (instrument.highestFret !== 22 && instrument.highestFret !== 24))
  ) {
    return;
  }

  const slots = staff.bars[0]?.voices.map(({ voice }) => voice) ?? [];
  if (
    slots.length < 2 ||
    !slots.includes(1) ||
    !slots.includes(focus.voice) ||
    new Set(slots).size !== slots.length ||
    slots.some((voice) => !Number.isInteger(voice) || voice < 1 || voice > 4) ||
    staff.bars.some(
      ({ voices }) =>
        voices.length !== slots.length || slots.some((slot) => !voices.some(({ voice }) => voice === slot)),
    )
  )
    return;

  // Translucent ink leaves coincident black material black even when an inactive voice paints last.
  const dim = new model.Color(0, 0, 0, 105);
  return { focus, dim, sharedDynamic: new model.Color(dim.r, dim.g, dim.b, dim.a) };
}

export function mutedInk(ink: VoiceInk | undefined, staff: Name, voice: number): VoiceInk | undefined {
  return ink?.focus.staff === staff && ink.focus.voice !== voice ? ink : undefined;
}

/** An explicit rest can share a body only at the same written onset and rendered duration. */
export function restInkKey(onset: Exact, beat: model.Beat): string {
  return `${onset}:${beat.playbackDuration}`;
}
