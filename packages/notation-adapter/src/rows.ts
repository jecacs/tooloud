import { model, platform } from "@coderline/alphatab/core";
import type { NoteView } from "./contract.ts";
import { pickingSlashes } from "./fretted-techniques.ts";

/** The air between two numbers of a row in alphaTab's units, so that 1 and 2 never look like 12. */
const AIR = 7;
const DEAD_LABEL = "x";

/** One label of a row. Its place is known as soon as alphaTab has measured it. */
interface Member {
  readonly row: readonly string[];
  readonly index: number;
  readonly air: number;
  left: number;
  width: number;
}

const sum = (numbers: readonly number[]) => numbers.reduce((total, number) => total + number, 0);

/**
 * TAB labels that stand side by side because they sound on one string at one
 * time.
 *
 * Nobody can play such notes, but a musician has to read and pick each of them,
 * and alphaTab prints all numbers of a string at the same point. So alphaTab
 * gets a stand-in for each of these frets: a negative number, which no fret has,
 * as wide as the whole row. alphaTab centers it on the beat, keeps the neighbors
 * away from it and leaves a hole for it in the string. Where alphaTab prints a
 * stand-in, the real label appears at its own place in the row.
 */
export class FretRows {
  readonly #members = new Map<model.Note, Member>();
  readonly #standIns = new Map<string, Member>();

  /** Lines notes up from left to right. */
  add(notes: readonly model.Note[], labels: readonly string[]): void {
    for (const [index, note] of notes.entries()) {
      const member: Member = { row: labels, index, air: notes.length > 1 ? AIR : 0, left: 0, width: 0 };
      if (note.isDead) {
        // Native dead notes bypass the stand-in in TAB. Keep the same staff head
        // with a style and let the existing row draw and measure the x.
        note.isDead = false;
        note.style = new model.NoteStyle();
        note.style.noteHead = model.MusicFontSymbol.NoteheadXOrnate;
      }
      note.fret = -1 - this.#standIns.size;
      this.#standIns.set(String(note.fret), member);
      this.#members.set(note, member);
    }
  }

  /** Teaches the canvas to measure and print shared rows and dead labels. */
  printOn(canvas: platform.ICanvas, tabFont: model.Font, scale: number): void {
    const measure = canvas.measureText.bind(canvas);
    const print = canvas.fillText.bind(canvas);
    const widths = new Map<string, number>();
    const measureLabel = (text: string) => {
      const measured = measure(text);
      if (/^\d+$/.test(text)) return measured;
      let width = widths.get(text);
      if (width === undefined) {
        width = labelWidth(text, canvas.font, scale, measured.width);
        widths.set(text, width);
      }
      return { width, height: measured.height };
    };
    canvas.measureText = (text) => {
      if (canvas.font !== tabFont) return measure(text);
      const member = this.#standIns.get(text);
      if (!member) return measureLabel(text);
      const { row, index, air } = member;
      const widths = row.map((label) => measureLabel(label).width);
      // Half of the air stands at each end, so the row of the next beat is farther away than its own labels.
      member.left = sum(widths.slice(0, index)) + (index + 0.5) * air;
      member.width = widths[index] ?? 0;
      return { width: sum(widths) + row.length * air, height: measure(row[index] ?? "").height };
    };
    canvas.fillText = (text, x, y) => {
      if (canvas.font !== tabFont) return print(text, x, y);
      const member = this.#standIns.get(text);
      const label = member ? (member.row[member.index] ?? "") : text;
      const left = x + (member?.left ?? 0);
      if (/^\d+$/.test(label) || (!member && label !== DEAD_LABEL)) {
        print(label, left, y);
        return;
      }
      const { textAlign } = canvas;
      canvas.textAlign = platform.TextAlign.Center;
      try {
        print(label, left + measureLabel(label).width / 2, y);
      } finally {
        canvas.textAlign = textAlign;
      }
    };
  }

  /** Where a note stands in its row, in alphaTab's units. Null for a note alone on its string. */
  placeOf(note: model.Note): { readonly left: number; readonly width: number } | null {
    const member = this.#members.get(note);
    if (member && !(member.width > 0)) throw new Error("alphaTab did not measure a shared TAB label.");
    return member ?? null;
  }
}

/** The physical fret stays in Rust's projection even when the renderer needs a private label key. */
export function fretLabel(note: model.Note, view: NoteView | undefined): string {
  const fret = String(note.fret);
  if (note.isDead) return DEAD_LABEL;
  if (view?.articulation === "ghost") return `(${fret})`;
  if (view?.articulation === "naturalHarmonic" && view.harmonic) return `<${view.harmonic.touch}>`;
  if (view?.articulation === "artificialHarmonic" && view.harmonic) return `${fret}<${view.harmonic.touch}>`;
  return fret + "/".repeat(pickingSlashes(view?.articulation));
}

/** alphaTab rounds character widths down. Measure decorated ink in its actual SVG font. */
function labelWidth(label: string, font: model.Font, scale: number, fallback: number): number {
  const context = globalThis.document?.createElement("canvas").getContext("2d");
  if (!context) return fallback;
  context.font = font.toCssString(scale);
  context.textAlign = "center";
  const { actualBoundingBoxLeft, actualBoundingBoxRight } = context.measureText(label);
  // Half a CSS pixel per side lets the sampled edge stay inside the hit box.
  const cssWidth = 2 * Math.max(actualBoundingBoxLeft, actualBoundingBoxRight) + 1;
  return Math.max(fallback, cssWidth / scale);
}
