import {
  type FrettedVibrato,
  type Instrument,
  isSingleNoteArticulation,
  type NoteView,
} from "@too-loud/notation-adapter";

export const TREMOLO_BAR_VIBRATO = {
  slight: "Slight tremolo-bar vibrato",
  wide: "Wide tremolo-bar vibrato",
} as const satisfies Record<FrettedVibrato, string>;

/** Whether all tones belong to a fretted attack that can carry the shared gesture. */
export function eligibleTremoloBarAttack(notes: readonly NoteView[], instrument: Instrument | undefined): boolean {
  return (
    instrument?.kind === "fretted" &&
    notes.some((note) => note.articulation !== "dead") &&
    notes.every(
      (note) =>
        note.stop &&
        note.stop.string > 0 &&
        note.stop.string <= instrument.strings.length &&
        note.percussion === null &&
        !isSingleNoteArticulation(note.articulation) &&
        !note.bend &&
        !note.tieFrom &&
        !note.tieTo &&
        !note.tieEndpoint &&
        !note.transitionFrom &&
        !note.transitionTo,
    )
  );
}
