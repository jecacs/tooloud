import { isBend, type ScoreWindow } from "./contract.ts";
import { playableStop, validPitchSpelling } from "./fretted-projection.ts";

/** A renderable bend projection needs intact nesting and playable, independent tones. */
export function validScoreBends(score: unknown): boolean {
  if (!isRecord(score)) return false;
  const { parts } = score as Partial<ScoreWindow>;
  if (!isList(parts)) return false;
  for (const part of parts) {
    if (!isRecord(part) || !isRecord(part.instrument) || !isList(part.staves)) return false;
    const { instrument } = part;
    for (const staff of part.staves) {
      if (!isRecord(staff) || !isList(staff.bars)) return false;
      for (const bar of staff.bars) {
        if (!isRecord(bar) || !isList(bar.voices)) return false;
        for (const voice of bar.voices) {
          if (!isRecord(voice) || !isList(voice.cells)) return false;
          for (const cell of voice.cells) {
            if (!isRecord(cell)) return false;
            if (cell.kind === "rest" || cell.kind === "space") continue;
            if (cell.kind !== "notes" || !isList(cell.notes)) return false;
            for (const note of cell.notes) {
              if (!isRecord(note) || typeof note.note !== "string" || !note.note) return false;
              if (!Object.hasOwn(note, "bend")) continue;
              if (
                instrument.kind !== "fretted" ||
                !isBend(note.bend) ||
                !validPitchSpelling(note.written) ||
                !validPitchSpelling(note.sounding) ||
                note.letRing ||
                note.palmMute ||
                note.articulation ||
                note.vibrato ||
                note.tieFrom ||
                note.tieTo ||
                note.tieEndpoint ||
                note.transitionFrom ||
                note.transitionTo ||
                cell.tremoloBarVibrato
              )
                return false;
              const stop = playableStop(note, instrument);
              if (!stop || stop.fret === 0 || note.bend.some(([, height]) => 2 * stop.midi + height > 2 * 127))
                return false;
            }
          }
        }
      }
    }
  }
  return true;
}

function isRecord(value: unknown): boolean {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function isList<T>(value: readonly T[] | undefined): value is readonly T[] {
  return Array.isArray(value);
}
