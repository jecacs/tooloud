import { type Cell, isTransitionKind, type Name, type NoteView, type TransitionKind } from "@too-loud/notation-adapter";
import type { Page } from "../session/protocol.ts";
import { BASES, compare, EXACT_ONSET, fraction, writtenEnd } from "./written-time.ts";

export const TRANSITIONS = {
  shiftSlide: "Shift slide",
  legatoSlide: "Legato slide",
  hammerOn: "Hammer-on",
  pullOff: "Pull-off",
} as const satisfies Record<TransitionKind, string>;

function transitionObject(value: unknown): value is { readonly note: Name } {
  return (
    !!value &&
    typeof value === "object" &&
    !Array.isArray(value) &&
    Object.keys(value).length === 2 &&
    "note" in value &&
    typeof value.note === "string" &&
    value.note.length > 0
  );
}

function validLink(value: unknown): boolean {
  return transitionObject(value) && "kind" in value && isTransitionKind(value.kind);
}

function validCandidate(value: unknown): boolean {
  return transitionObject(value) && "ascending" in value && typeof value.ascending === "boolean";
}

function hasTransition(note: NoteView): boolean {
  return (
    Object.hasOwn(note, "transitionTo") ||
    Object.hasOwn(note, "transitionFrom") ||
    Object.hasOwn(note, "transitionCandidate")
  );
}

function frettedCell(cell: Cell): cell is Extract<Cell, { kind: "notes" }> {
  return cell.kind === "notes" && !cell.tremoloBarVibrato;
}

function frettedTone(note: NoteView) {
  return note.stop &&
    note.written &&
    note.sounding &&
    typeof note.midi === "number" &&
    !note.tieTo &&
    !note.tieFrom &&
    !note.tieEndpoint &&
    !note.palmMute &&
    !note.letRing &&
    !note.articulation &&
    !note.vibrato
    ? { stop: note.stop, midi: note.midi }
    : null;
}

function adjacent(from: Cell, to: Cell): boolean {
  const { base, dots, tuplet } = from.value;
  return (
    typeof from.onset === "string" &&
    typeof to.onset === "string" &&
    EXACT_ONSET.test(from.onset) &&
    EXACT_ONSET.test(to.onset) &&
    BASES.includes(base) &&
    Number.isInteger(dots) &&
    dots >= 0 &&
    dots <= 4 &&
    (tuplet === null ||
      (Number.isInteger(tuplet?.actual) &&
        tuplet.actual >= 1 &&
        tuplet.actual <= 65535 &&
        Number.isInteger(tuplet.normal) &&
        tuplet.normal >= 1 &&
        tuplet.normal <= 65535)) &&
    compare(writtenEnd(fraction(from.onset), from.value), fraction(to.onset)) === 0n
  );
}

function matchingTone(
  cell: Cell | undefined,
  home: Extract<Cell, { kind: "notes" }>,
  source: NoteView,
  name: Name,
  predecessor = false,
): NoteView | undefined {
  if (
    !cell ||
    !frettedCell(cell) ||
    cell.event === home.event ||
    !(predecessor ? adjacent(cell, home) : adjacent(home, cell))
  )
    return undefined;
  const tone = cell.notes.find((note) => note.note === name);
  if (!tone || source.note === tone.note) return undefined;
  const a = frettedTone(source);
  const b = frettedTone(tone);
  return a &&
    b &&
    a.stop.string === b.stop.string &&
    a.stop.fret !== b.stop.fret &&
    a.midi !== b.midi &&
    Math.sign(b.stop.fret - a.stop.fret) === Math.sign(b.midi - a.midi)
    ? tone
    : undefined;
}

/** All marks must name reciprocal, distinct tones on adjacent projected attacks of one lane. */
export function validTransitionProjection({ score }: Page): boolean {
  const names = new Set<Name>();
  for (const part of score.parts) {
    for (const own of part.staves) {
      for (const bar of own.bars) {
        for (const { cells } of bar.voices) {
          for (const [index, cell] of cells.entries()) {
            if (cell.kind !== "notes") continue;
            for (const note of cell.notes) {
              if (names.has(note.note)) return false;
              names.add(note.note);
              if (!hasTransition(note)) continue;
              if (
                part.instrument.kind !== "fretted" ||
                !frettedCell(cell) ||
                !validProjectedTransition(note, cell, cells[index - 1], cells[index + 1])
              )
                return false;
            }
          }
        }
      }
    }
  }
  return true;
}

function validProjectedTransition(
  note: NoteView,
  home: Extract<Cell, { kind: "notes" }>,
  previous: Cell | undefined,
  next: Cell | undefined,
) {
  const { transitionFrom: incoming, transitionTo: outgoing, transitionCandidate: candidate } = note;
  if (Object.hasOwn(note, "transitionFrom")) {
    if (!incoming || !validLink(incoming)) return false;
    const source = matchingTone(previous, home, note, incoming.note, true);
    if (source?.transitionTo?.note !== note.note || source.transitionTo.kind !== incoming.kind) return false;
  }
  if (Object.hasOwn(note, "transitionTo")) {
    if (!outgoing || !validLink(outgoing)) return false;
    const target = matchingTone(next, home, note, outgoing.note);
    if (target?.transitionFrom?.note !== note.note || target.transitionFrom.kind !== outgoing.kind) return false;
    const ascending = (note.midi ?? 0) < (target.midi ?? 0);
    if ((outgoing.kind === "hammerOn" && !ascending) || (outgoing.kind === "pullOff" && ascending)) return false;
  }
  if (Object.hasOwn(note, "transitionCandidate")) {
    if (!candidate || !validCandidate(candidate)) return false;
    const target = matchingTone(next, home, note, candidate.note);
    if (
      !target ||
      candidate.ascending !== (note.midi ?? 0) < (target.midi ?? 0) ||
      (outgoing !== undefined && outgoing.note !== target.note) ||
      (target.transitionFrom !== undefined && target.transitionFrom.note !== note.note)
    )
      return false;
  }
  return true;
}
