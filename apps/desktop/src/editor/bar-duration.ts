import type { BarView, Cell, MeasureHead, Name, ScoreWindow, WrittenValue } from "@too-loud/notation-adapter";
import type { Page, SessionPort } from "../session/protocol.ts";
import { BASES, WINDOW } from "./editor.ts";

export type BarDuration =
  | { readonly kind: "full" }
  | {
      readonly kind: "incomplete";
      readonly bar: number;
      readonly track: number;
      readonly staff: number;
      readonly voice: number;
    };

type Incomplete = Extract<BarDuration, { kind: "incomplete" }>;

// The project core bounds the written grid by Timeline::MAX_OCCURRENCES.
const MAX_MEASURES = 65_536;
// Bound validation work even if a projection has many voices or a malformed cell array.
const MAX_CELLS = 1_000_000;
// Match the exact onset wire shape used by the editor.
const EXACT_ONSET = /^(0|[1-9]\d{0,18})(\/[1-9]\d{0,19})?$/;
const QUARTER: WrittenValue = { base: "quarter", dots: 0, tuplet: null };
const invalid = () => new Error("The bar projection is incomplete or does not match the open score.");
const named = (value: Name) => typeof value === "string" && value.length > 0;
const integerIn = (value: number, min: number, max: number) => Number.isInteger(value) && value >= min && value <= max;

/** Read only the written grid. Rust projects each unwritten interval as space. */
export async function checkBarDuration(
  port: Pick<SessionPort, "read">,
  page: Page,
  signal: AbortSignal,
): Promise<BarDuration> {
  const { score: source, staff, voice } = page;
  if (!integerIn(source.measureCount, 1, MAX_MEASURES) || !source.measures.length || !source.parts.length) {
    throw invalid();
  }
  const known = new Map<Name, number>(source.measures.map(({ measure, number }) => [measure, number]));
  const visible = new Map<number, number>(source.measures.map(({ number }, index) => [number, index]));
  const budget = { left: MAX_CELLS };
  for (let first = 1; first <= source.measureCount; first += WINDOW) {
    signal.throwIfAborted();
    const count = Math.min(WINDOW, source.measureCount - first + 1);
    const reply = await port.read(source.session, { first, count, step: QUARTER, staff, voice, caret: null });
    signal.throwIfAborted();
    const { score } = reply;
    if (
      reply.staff !== staff ||
      reply.voice !== voice ||
      score.session !== source.session ||
      score.revision !== source.revision ||
      score.measureCount !== source.measureCount ||
      !arrayOfLength(score.measures, count) ||
      !arrayOfLength(score.parts, source.parts.length)
    ) {
      throw invalid();
    }
    const gap = firstSpace(score, source, first, known, visible, budget);
    if (gap) return gap;
  }
  return { kind: "full" };
}

function firstSpace(
  score: ScoreWindow,
  source: ScoreWindow,
  first: number,
  known: Map<Name, number>,
  visible: ReadonlyMap<number, number>,
  budget: { left: number },
): Incomplete | undefined {
  let gap: Incomplete | undefined;
  for (const [barIndex, head] of score.measures.entries()) {
    const bar = first + barIndex;
    const overlap = visible.get(bar);
    const previous = known.get(head?.measure);
    if (!head || head.number !== bar || !named(head.measure) || (previous !== undefined && previous !== bar)) {
      throw invalid();
    }
    if (overlap !== undefined && !sameMeasure(head, source.measures[overlap])) throw invalid();
    known.set(head.measure, bar);

    for (const [trackIndex, expectedPart] of source.parts.entries()) {
      const part = score.parts[trackIndex];
      if (
        !part ||
        part.part !== expectedPart.part ||
        part.instrument?.kind !== expectedPart.instrument.kind ||
        !expectedPart.staves.length ||
        !arrayOfLength(part.staves, expectedPart.staves.length)
      ) {
        throw invalid();
      }
      for (const [staffIndex, expectedStaff] of expectedPart.staves.entries()) {
        const staff = part.staves[staffIndex];
        if (!staff || staff.staff !== expectedStaff.staff || !arrayOfLength(staff.bars, score.measures.length)) {
          throw invalid();
        }
        const shown = staff.bars[barIndex];
        const overlapBar = overlap === undefined ? undefined : expectedStaff.bars[overlap];
        const voices = expectedStaff.bars[0]?.voices;
        if (shown?.measure !== head.measure || !voices?.length || !arrayOfLength(shown.voices, voices.length)) {
          throw invalid();
        }
        for (const [voiceIndex, expected] of voices.entries()) {
          const slot = shown.voices[voiceIndex];
          if (slot?.voice !== expected.voice || !completeCells(slot, overlapBar?.voices[voiceIndex]?.cells, budget)) {
            throw invalid();
          }
          if (!gap && slot.hasGap) {
            gap = { kind: "incomplete", bar, track: trackIndex + 1, staff: staffIndex + 1, voice: slot.voice };
          }
        }
      }
    }
  }
  return gap;
}

function arrayOfLength(items: readonly unknown[], count: number): boolean {
  return Array.isArray(items) && items.length === count;
}

function sameMeasure(head: MeasureHead, visible: MeasureHead | undefined): boolean {
  return (
    !!visible &&
    head.measure === visible.measure &&
    head.section === visible.section &&
    head.meter?.beats === visible.meter?.beats &&
    head.meter?.unit === visible.meter?.unit
  );
}

function completeCells(
  { cells, cellCount, hasGap }: BarView["voices"][number],
  visible: readonly Cell[] | undefined,
  budget: { left: number },
): boolean {
  if (
    !Array.isArray(cells) ||
    cells.length !== cellCount ||
    typeof hasGap !== "boolean" ||
    cells[0]?.onset !== "0" ||
    (visible && cells.length !== visible.length) ||
    cells.length > budget.left
  ) {
    return false;
  }
  budget.left -= cells.length;
  const onsets = new Set<string>();
  let sawSpace = false;
  for (const [index, cell] of cells.entries()) {
    if (
      !cell ||
      typeof cell.onset !== "string" ||
      !EXACT_ONSET.test(cell.onset) ||
      onsets.has(cell.onset) ||
      !validValue(cell.value)
    ) {
      return false;
    }
    onsets.add(cell.onset);
    const before = visible?.[index];
    if (before && (cell.kind !== before.kind || cell.onset !== before.onset || !sameValue(cell.value, before.value))) {
      return false;
    }
    if (cell.kind === "space") {
      sawSpace = true;
      continue;
    }
    if ((cell.kind !== "notes" && cell.kind !== "rest") || !named(cell.event)) return false;
    if (before && (before.kind === "space" || cell.event !== before.event)) return false;
    if (cell.kind === "notes") {
      if (!Array.isArray(cell.notes) || !cell.notes.length || cell.notes.length > budget.left) return false;
      budget.left -= cell.notes.length;
      if (before?.kind === "notes" && cell.notes.length !== before.notes.length) return false;
      for (const [index, note] of cell.notes.entries()) {
        if (!named(note?.note) || (before?.kind === "notes" && note.note !== before.notes[index]?.note)) return false;
      }
    }
  }
  return sawSpace === hasGap;
}

function validValue(value: WrittenValue): boolean {
  return (
    !!value &&
    BASES.includes(value.base) &&
    integerIn(value.dots, 0, 4) &&
    (value.tuplet === null ||
      (!!value.tuplet && integerIn(value.tuplet.actual, 1, 65_535) && integerIn(value.tuplet.normal, 1, 65_535)))
  );
}

function sameValue(a: WrittenValue, b: WrittenValue): boolean {
  return (
    a.base === b.base &&
    a.dots === b.dots &&
    a.tuplet?.actual === b.tuplet?.actual &&
    a.tuplet?.normal === b.tuplet?.normal
  );
}
