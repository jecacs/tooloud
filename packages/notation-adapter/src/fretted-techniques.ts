import type {
  Cell,
  HarmonicView,
  Instrument,
  NoteView,
  ScoreWindow,
  SingleNoteArticulation,
  WrittenValue,
} from "./contract.ts";
import { isPickStroke, SINGLE_NOTE_ARTICULATIONS } from "./contract.ts";
import { playableStop, validPitchSpelling } from "./fretted-projection.ts";
import { checkedWrittenEnd } from "./written-time.ts";

const EARLIER_ARTICULATIONS = new Set(["dead", "staccato", "accent", "heavyAccent", "tenuto"]);

/** Mirrors the core BeatText value. Count Unicode scalars and preserve their original spelling. */
export function isBeatText(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length > 0 &&
    value.length <= 64 &&
    [...value].length <= 32 &&
    !/^\p{White_Space}|\p{White_Space}$/u.test(value) &&
    !/[<>\p{Cc}\p{Cs}\u2028-\u202e\u2066-\u2069]/u.test(value)
  );
}

export function isSingleNoteArticulation(value: unknown): value is SingleNoteArticulation {
  return SINGLE_NOTE_ARTICULATIONS.some((kind) => kind === value);
}

const PICKING_SLASHES = { tremoloEighth: 1, tremoloSixteenth: 2, tremoloThirtySecond: 3 } as const;

export function pickingSlashes(kind: NoteView["articulation"]): number {
  return kind === "tremoloEighth" || kind === "tremoloSixteenth" || kind === "tremoloThirtySecond"
    ? PICKING_SLASHES[kind]
    : 0;
}

export function validPickingDuration(kind: SingleNoteArticulation, value: WrittenValue): boolean {
  const length = checkedWrittenEnd("0", value);
  if (!length) return false;
  const strokes = pickingSlashes(kind);
  return strokes === 0 || length[0] << BigInt(strokes) > length[1];
}

/** Checks eligibility and received facts. Only the Rust projection supplies the target to display. */
export function harmonicTarget(
  kind: "naturalHarmonic" | "artificialHarmonic",
  midi: number,
  fret: number,
  highestRelativeFret: number,
): HarmonicView | null {
  if (
    !Number.isInteger(midi) ||
    midi < 0 ||
    midi > 127 ||
    !Number.isInteger(fret) ||
    fret < 1 ||
    !Number.isInteger(highestRelativeFret) ||
    highestRelativeFret > 255 ||
    fret > highestRelativeFret ||
    midi < fret
  )
    return null;
  if (kind === "artificialHarmonic") {
    const touch = fret + 12;
    return touch <= highestRelativeFret && midi <= 115 ? { key: midi + 12, touch } : null;
  }
  const node = fret === 5 || fret === 24 ? 24 : fret === 7 || fret === 19 ? 19 : fret === 12 ? 12 : null;
  if (node === null) return null;
  const key = midi - fret + node;
  return key <= 127 ? { key, touch: fret } : null;
}

export function validHarmonicView(
  kind: SingleNoteArticulation,
  midi: number,
  fret: number,
  highestRelativeFret: number,
  harmonic: unknown,
): boolean {
  if (kind !== "naturalHarmonic" && kind !== "artificialHarmonic") return harmonic === undefined;
  const expected = harmonicTarget(kind, midi, fret, highestRelativeFret);
  return (
    expected !== null &&
    isRecord(harmonic) &&
    Object.keys(harmonic).length === 2 &&
    Object.hasOwn(harmonic, "key") &&
    Object.hasOwn(harmonic, "touch") &&
    harmonic.key === expected.key &&
    harmonic.touch === expected.touch
  );
}

/** Verifies written techniques before the page enters a drawing or an edit transaction. */
export function validScoreFrettedTechniques(score: unknown): boolean {
  if (!isRecord(score)) return false;
  const { parts } = score as Partial<ScoreWindow>;
  if (!isList(parts)) return false;
  for (const part of parts) {
    if (!isRecord(part) || !isRecord(part.instrument) || !isList(part.staves)) return false;
    for (const staff of part.staves) {
      if (!isRecord(staff) || !isList(staff.bars)) return false;
      for (const bar of staff.bars) {
        if (!isRecord(bar) || !isList(bar.voices)) return false;
        for (const voice of bar.voices) {
          if (!isRecord(voice) || !isList(voice.cells)) return false;
          for (const cell of voice.cells) {
            if (!isRecord(cell) || Object.hasOwn(cell, "harmonic")) return false;
            const hasPickStroke = "pickStroke" in cell;
            const hasBeatText = "beatText" in cell;
            if (
              (hasPickStroke || hasBeatText) &&
              ((hasPickStroke && (!Object.hasOwn(cell, "pickStroke") || !isPickStroke(cell.pickStroke))) ||
                (hasBeatText && (!Object.hasOwn(cell, "beatText") || !isBeatText(cell.beatText))) ||
                cell.kind !== "notes" ||
                part.instrument.kind !== "fretted" ||
                !isList(cell.notes) ||
                cell.notes.length === 0 ||
                (hasBeatText && (!Object.hasOwn(cell, "event") || typeof cell.event !== "string" || !cell.event)))
            )
              return false;
            if (cell.kind === "rest" || cell.kind === "space") continue;
            if (cell.kind !== "notes" || !isList(cell.notes)) return false;
            for (const note of cell.notes) {
              if (!isRecord(note) || "pickStroke" in note || "beatText" in note) return false;
              if (hasBeatText && !hasFrettedStop(note)) return false;
              const { articulation } = note;
              if (isSingleNoteArticulation(articulation)) {
                if (!validMarkedTone(note, articulation, cell, part.instrument)) return false;
              } else if (
                "harmonic" in note ||
                (articulation !== undefined && !EARLIER_ARTICULATIONS.has(articulation))
              ) {
                return false;
              }
            }
          }
        }
      }
    }
  }
  return true;
}

function hasFrettedStop({ stop, percussion }: NoteView): boolean {
  // An unplayable stop can carry a project diagnostic and still belongs to a fretted tone.
  return (
    isRecord(stop) &&
    Number.isInteger(stop.string) &&
    stop.string > 0 &&
    stop.string <= 255 &&
    Number.isInteger(stop.fret) &&
    stop.fret >= 0 &&
    stop.fret <= 255 &&
    percussion === null
  );
}

function validMarkedTone(
  note: NoteView,
  kind: SingleNoteArticulation,
  cell: Extract<Cell, { kind: "notes" }>,
  instrument: Instrument,
): boolean {
  if (
    instrument.kind !== "fretted" ||
    instrument.highestFret > 255 ||
    !validPitchSpelling(note.written) ||
    !validPitchSpelling(note.sounding) ||
    !validPickingDuration(kind, cell.value) ||
    note.letRing ||
    note.palmMute ||
    note.vibrato ||
    note.bend ||
    note.tieFrom ||
    note.tieTo ||
    note.tieEndpoint ||
    note.transitionFrom ||
    note.transitionTo ||
    cell.tremoloBarVibrato
  )
    return false;
  const stop = playableStop(note, instrument);
  if (!stop || ("harmonic" in note && (!note.harmonic || !Object.hasOwn(note, "harmonic")))) return false;
  return validHarmonicView(kind, stop.midi, stop.fret, instrument.highestFret - instrument.capo, note.harmonic);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function isList<T>(value: readonly T[] | undefined): value is readonly T[] {
  return Array.isArray(value);
}
