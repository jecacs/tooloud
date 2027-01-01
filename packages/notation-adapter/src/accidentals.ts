import { model } from "@coderline/alphatab/core";
import type { NoteView, Pitch, WrittenValue } from "./contract.ts";
import type { Drawing, DrawnBar } from "./model.ts";
import { compare, type Fraction, fraction, writtenEnd } from "./written-time.ts";

const SIGNS: Readonly<Record<number, model.AccidentalType | undefined>> = {
  [-2]: model.AccidentalType.DoubleFlat,
  [-1]: model.AccidentalType.Flat,
  0: model.AccidentalType.Natural,
  1: model.AccidentalType.Sharp,
  2: model.AccidentalType.DoubleSharp,
};

interface Attack {
  readonly note: model.Note;
  readonly view: NoteView;
  readonly onset: Fraction;
  readonly value: WrittenValue;
  readonly voice: number;
  readonly pitch: Pitch;
}

interface Slot {
  readonly onset: Fraction;
  readonly attacks: readonly Attack[];
  readonly conflict: boolean;
}

type BarSigns = Map<model.Note, model.AccidentalType>;

export interface AccidentalPlan {
  readonly signs: ReadonlyMap<model.Note, model.AccidentalType>;
  readonly conflicts: readonly Slot[];
  readonly tieSigns?: {
    readonly source: model.Bar;
    /** Whether each sign in the measured union is painted when its origin is on this system. */
    readonly inSystem: ReadonlyMap<model.Note, boolean>;
  };
}

/** Plans written positions shared by voices or continued from the preceding bar. */
export function planAccidentals(drawing: Drawing): ReadonlyMap<model.Bar, AccidentalPlan> {
  const positions = new Map([...drawing.bars].map(([bar, drawn]) => [bar, writtenPositions(drawn, drawing.notes)]));
  const planned = new Map<model.Bar, AccidentalPlan>();
  for (const [bar, written] of positions) {
    const signs: BarSigns = new Map();
    const conflicts: Slot[] = [];
    const inSystem = new Map<model.Note, boolean>();
    const source = bar.previousBar;
    const prior = source?.keySignature === bar.keySignature && source ? positions.get(source) : undefined;
    for (const [position, slots] of written) {
      const first = slots[0]?.attacks[0];
      if (!first) continue;
      const shared = slots.some(({ attacks }) => attacks.some(({ voice }) => voice !== first.voice));
      const continued = continuedNotes(slots, prior?.get(position));
      if (!shared && continued.size === 0) continue;
      if (shared)
        conflicts.push(
          ...slots.filter(
            ({ attacks, conflict }) => conflict && attacks.some(({ voice }) => voice !== attacks[0]?.voice),
          ),
        );
      const key = bar.keySignature;
      const keys = key < 0 ? "BEADGCF" : "FCGDAEB";
      const inKey = keys.slice(0, Math.abs(key)).includes(first.pitch.step);
      const keyAlteration = inKey ? Math.sign(key) : 0;
      planPosition(slots, keyAlteration, signs);
      if (!continued.size) continue;
      const tied: BarSigns = new Map();
      planPosition(slots, keyAlteration, tied, continued);
      for (const [note, sign] of tied) {
        const ordinary = signs.get(note);
        if (sign === ordinary || ordinary === undefined) continue;
        inSystem.set(note, sign !== model.AccidentalType.None);
        if (ordinary === model.AccidentalType.None) signs.set(note, sign);
      }
    }
    if (signs.size)
      planned.set(bar, { signs, conflicts, ...(source && inSystem.size && { tieSigns: { source, inSystem } }) });
  }
  return planned;
}

function writtenPositions({ bar, beats }: DrawnBar, notes: Drawing["notes"]): ReadonlyMap<string, Slot[]> {
  const positions = new Map<string, Attack[]>();
  for (const [lane, { voice, cells }] of bar.voices.entries()) {
    for (const [index, cell] of cells.entries()) {
      const beat = beats[lane]?.[index];
      if (cell.kind !== "notes" || !beat) continue;
      const onset = fraction(cell.onset);
      for (const note of beat.notes) {
        const view = notes.get(note)?.view;
        const pitch = view?.written;
        if (!view || !pitch || note.isPercussion) continue;
        const key = `${pitch.step}${pitch.octave}`;
        const attack = { note, view, onset, value: cell.value, voice, pitch };
        const position = positions.get(key);
        if (position) position.push(attack);
        else positions.set(key, [attack]);
      }
    }
  }
  return new Map([...positions].map(([key, attacks]) => [key, slotsOf(attacks)]));
}

function slotsOf(attacks: Attack[]): Slot[] {
  // Stable sort keeps the source-order owner of a sign at an exact unison.
  attacks.sort((a, b) => {
    const order = compare(a.onset, b.onset);
    return order < 0n ? -1 : order > 0n ? 1 : 0;
  });
  const slots: Slot[] = [];
  for (let start = 0; start < attacks.length; ) {
    const first = attacks[start];
    if (!first) break;
    let end = start + 1;
    for (let next = attacks[end]; next && compare(first.onset, next.onset) === 0n; next = attacks[end]) {
      end += 1;
    }
    const simultaneous = attacks.slice(start, end);
    slots.push({
      onset: first.onset,
      attacks: simultaneous,
      conflict: simultaneous.some(({ pitch }) => pitch.alteration !== first.pitch.alteration),
    });
    start = end;
  }
  return slots;
}

function continuedNotes(slots: readonly Slot[], previous?: readonly Slot[]): ReadonlySet<model.Note> {
  const continued = new Set<model.Note>();
  if (!previous || !slots[0]?.attacks.some(({ view, onset }) => onset[0] === 0n && view.tieFrom)) return continued;
  const sources = new Map<string, Attack>();
  for (const slot of previous) {
    if (slot.conflict) continue;
    for (const attack of slot.attacks) {
      if (attack.view.tieTo) sources.set(attack.view.note, attack);
    }
  }
  const chain = new Map<string, Attack>();
  for (const slot of slots) {
    if (slot.conflict) continue;
    for (const attack of slot.attacks) {
      const { view, onset } = attack;
      if (!view.tieFrom || view.articulation === "dead") continue;
      // Rust validates cross-bar adjacency. Follow only a reciprocal edge at the written downbeat.
      const from = onset[0] === 0n ? sources.get(view.tieFrom) : chain.get(view.tieFrom);
      if (
        from?.view.tieTo !== view.note ||
        from.view.articulation === "dead" ||
        from.voice !== attack.voice ||
        from.pitch.alteration !== attack.pitch.alteration ||
        (onset[0] !== 0n && compare(writtenEnd(from.onset, from.value), onset) !== 0n)
      )
        continue;
      continued.add(attack.note);
      chain.set(view.note, attack);
    }
  }
  return continued;
}

function planPosition(
  slots: readonly Slot[],
  keyAlteration: number,
  planned: BarSigns,
  continued?: ReadonlySet<model.Note>,
): void {
  let previous: number | undefined = keyAlteration;
  for (const { attacks, conflict } of slots) {
    if (conflict) {
      const printed = new Set<number>();
      for (const {
        note,
        pitch: { alteration },
      } of attacks) {
        const sign = printed.has(alteration) ? model.AccidentalType.None : SIGNS[alteration];
        if (sign !== undefined) planned.set(note, sign);
        printed.add(alteration);
      }
      // The next clear onset restates the pitch after the conflicting spellings.
      previous = undefined;
      continue;
    }
    const owner = attacks.find(({ note }) => !continued?.has(note));
    for (const attack of attacks) {
      const sign =
        attack === owner && attack.pitch.alteration !== previous
          ? SIGNS[attack.pitch.alteration]
          : model.AccidentalType.None;
      if (sign !== undefined) planned.set(attack.note, sign);
    }
    if (owner) previous = owner.pitch.alteration;
  }
}
