import type { NoteBase, NoteView, PickStroke, Pitch, WrittenValue } from "@too-loud/notation-adapter";
import {
  currentCell,
  currentStop,
  type EditorState,
  isLocalFrettedTechnique,
  isTriplet,
  pitchAtCaret,
  selectedNote,
  TECHNIQUES,
  VIBRATO,
} from "./editor.ts";
import { namePitch } from "./tuning.ts";

const SIGNS: Readonly<Record<number, string>> = { [-2]: "𝄫", [-1]: "♭", 0: "", 1: "♯", 2: "𝄪" };

export const pitchText = ({ step, alteration, octave }: Pitch): string => `${step}${SIGNS[alteration] ?? ""}${octave}`;

export const PICK_STROKES: Readonly<Record<PickStroke, string>> = { up: "Upstroke", down: "Downstroke" };

export const BASE_NAMES: Readonly<Record<NoteBase, string>> = {
  whole: "Whole",
  half: "Half",
  quarter: "Quarter",
  eighth: "Eighth",
  sixteenth: "Sixteenth",
  thirtySecond: "Thirty-second",
  sixtyFourth: "Sixty-fourth",
  hundredTwentyEighth: "128th",
};

const DOT_NAMES = ["", "dotted ", "double-dotted ", "triple-dotted ", "quadruple-dotted "];

export function valueText(value: WrittenValue): string {
  const { base, dots, tuplet } = value;
  const length = `${DOT_NAMES[dots] ?? ""}${BASE_NAMES[base].toLowerCase()}`;
  if (!tuplet) return length;
  return isTriplet(value) ? `${length} triplet` : `${length} ${tuplet.actual}:${tuplet.normal} tuplet`;
}

/** Says where in its bar the caret is and what is there, for the eye and for screen readers. */
export function describe(state: EditorState): string {
  const { beat } = currentStop(state);
  const pitch = state.view === "staff" ? pitchAtCaret(state) : undefined;
  const line = state.view === "tab" ? `, string ${state.string}` : pitch ? `, at ${pitchText(pitch)}` : "";
  return `beat ${beat}${line}: ${contentText(state)}`;
}

function contentText(state: EditorState): string {
  const cell = currentCell(state);
  if (cell.kind === "space") return "empty";
  if (cell.kind === "rest") return `${valueText(cell.value)} rest`;
  const note = selectedNote(state);
  if (note) return `${noteText(note)}, ${valueText(cell.value)}`;
  const tones = cell.notes.length === 1 ? "a note on another string" : "notes on other strings";
  return `${tones}, ${valueText(cell.value)}`;
}

function noteText({ written, sounding, stop, percussion, articulation, harmonic, vibrato }: NoteView): string {
  const words = [percussion ?? (written ? pitchText(written) : "note")];
  if (articulation === "dead") words.push("unpitched stroke");
  else if (harmonic) words.push(`sounds ${namePitch(harmonic.key, "sharps")}, touch fret ${harmonic.touch}`);
  else if (sounding) words.push(`sounds ${pitchText(sounding)}`);
  if (stop) words.push(`string ${stop.string} fret ${stop.fret}`);
  if (articulation && isLocalFrettedTechnique(articulation)) words.push(TECHNIQUES[articulation]);
  if (vibrato) words.push(VIBRATO[vibrato]);
  return words.join(", ");
}
