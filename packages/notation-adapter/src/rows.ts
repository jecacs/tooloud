import type { model, platform } from "@coderline/alphatab/core";

/** The air between two numbers of a row in alphaTab's units, so that 1 and 2 never look like 12. */
const AIR = 7;

/** One number of a row. Its place is known as soon as alphaTab has measured it. */
interface Member {
  readonly row: readonly string[];
  readonly index: number;
  left: number;
  width: number;
}

const sum = (numbers: readonly number[]) => numbers.reduce((total, number) => total + number, 0);

/**
 * Fret numbers that stand side by side because they sound on one string at one
 * time.
 *
 * Nobody can play such notes, but a musician has to read and pick each of them,
 * and alphaTab prints all numbers of a string at the same point. So alphaTab
 * gets a stand-in for each of these frets: a negative number, which no fret has,
 * as wide as the whole row. alphaTab centers it on the beat, keeps the neighbors
 * away from it and leaves a hole for it in the string. Where alphaTab prints a
 * stand-in, the real number appears at its own place in the row.
 */
export class FretRows {
  readonly #members = new Map<model.Note, Member>();
  readonly #standIns = new Map<string, Member>();

  /** Lines notes up from left to right. */
  add(notes: readonly model.Note[]): void {
    const row = notes.map(({ fret }) => String(fret));
    for (const [index, note] of notes.entries()) {
      const member: Member = { row, index, left: 0, width: 0 };
      note.fret = -1 - this.#standIns.size;
      this.#standIns.set(String(note.fret), member);
      this.#members.set(note, member);
    }
  }

  /** Teaches the canvas of a renderer to measure and print the stand-ins. */
  printOn(canvas: platform.ICanvas): void {
    const measure = canvas.measureText.bind(canvas);
    const print = canvas.fillText.bind(canvas);
    canvas.measureText = (text) => {
      const member = this.#standIns.get(text);
      if (!member) return measure(text);
      const { row, index } = member;
      const widths = row.map((number) => measure(number).width);
      // Half of the air stands at each end of the row, so the row of the next beat is farther away than its own numbers.
      member.left = sum(widths.slice(0, index)) + (index + 0.5) * AIR;
      member.width = widths[index] ?? 0;
      return { width: sum(widths) + row.length * AIR, height: measure(row[index] ?? "").height };
    };
    canvas.fillText = (text, x, y) => {
      const member = this.#standIns.get(text);
      if (member) print(member.row[member.index] ?? "", x + member.left, y);
      else print(text, x, y);
    };
  }

  /** Where a note stands in its row, in alphaTab's units. Null for a note alone on its string. */
  placeOf(note: model.Note): { readonly left: number; readonly width: number } | null {
    return this.#members.get(note) ?? null;
  }
}
