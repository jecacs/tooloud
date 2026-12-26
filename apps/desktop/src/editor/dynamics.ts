import type { BarView, DynamicLevel, DynamicMark, Exact, Name } from "@too-loud/notation-adapter";
import type { Edit } from "../session/protocol.ts";

export const DYNAMICS = [
  ["ppp", "Pianississimo"],
  ["pp", "Pianissimo"],
  ["p", "Piano"],
  ["mp", "Mezzo-piano"],
  ["mf", "Mezzo-forte"],
  ["f", "Forte"],
  ["ff", "Fortissimo"],
  ["fff", "Fortississimo"],
] as const satisfies readonly (readonly [DynamicLevel, string])[];

export type DynamicEdit = Extract<Edit, { do: "setDynamic" | "removeDynamic" }>;

export interface DynamicGesture {
  readonly do: "dynamic";
  readonly edit: DynamicEdit;
  /** Null when removing a mark by its written position in the bar. */
  readonly note: Name | null;
}

interface BarDynamics {
  readonly staffMarks: ReadonlyMap<Exact, DynamicMark>;
  readonly voiceOverrides: ReadonlySet<Exact>;
  readonly readout: readonly DynamicMark[];
  readonly removable: ReadonlySet<Exact>;
}

const empty: BarDynamics = {
  staffMarks: new Map(),
  voiceOverrides: new Set(),
  readout: [],
  removable: new Set(),
};

const byBar = new WeakMap<BarView, BarDynamics>();

/** Index one immutable projection without retaining retired bars. */
export function dynamicsInBar(bar: BarView): BarDynamics {
  const marks = bar.dynamics;
  if (!marks?.length) return empty;
  const indexed = byBar.get(bar);
  if (indexed) return indexed;

  const staffMarks = new Map<Exact, DynamicMark>();
  const voiceOverrides = new Set<Exact>();
  const scoped = new Map<number, Set<Exact>>();
  for (const mark of marks) {
    const { onset, voice } = mark;
    if (voice === null) {
      staffMarks.set(onset, mark);
    } else {
      voiceOverrides.add(onset);
      const positions = scoped.get(voice);
      if (positions) positions.add(onset);
      else scoped.set(voice, new Set([onset]));
    }
  }

  const engraved = new Set<Exact>();
  for (const { voice, cells } of bar.voices) {
    const positions = scoped.get(voice);
    for (const cell of cells) {
      if (cell.kind === "notes" && staffMarks.has(cell.onset) && !positions?.has(cell.onset)) {
        engraved.add(cell.onset);
      }
    }
  }

  const readout: DynamicMark[] = [];
  const removable = new Set<Exact>();
  for (const mark of marks) {
    const { onset, voice } = mark;
    if (voice === null && engraved.has(onset)) continue;
    readout.push(mark);
    if (voice === null && bar.voices.length === 1 && !voiceOverrides.has(onset)) removable.add(onset);
  }
  const result = { staffMarks, voiceOverrides, readout, removable };
  byBar.set(bar, result);
  return result;
}

/** Marks the player needs to inspect independently of the engraved attack. */
export function barDynamicReadout(bar: BarView): readonly DynamicMark[] {
  return dynamicsInBar(bar).readout;
}
