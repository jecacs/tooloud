import type { BarView, Cell, Clef, Instrument, MeasureHead, Name, NoteView, Pitch } from "@too-loud/notation-adapter";
import { isStandardBass } from "@too-loud/notation-adapter";
import type { BarContextEdit, CaretStop, Edit, Page } from "../session/protocol.ts";
import { pitchMidi } from "./tuning.ts";
import { BASES, compare, type Fraction, fraction, writtenEnd } from "./written-time.ts";

export type BarContextKind = "meter" | "key" | "clef";

export type BarContextChoice =
  | { readonly kind: "meter"; readonly beats: number; readonly unit: number }
  | { readonly kind: "key"; readonly fifths: number | "inherit" }
  | { readonly kind: "clef"; readonly clef: Clef | "inherit" };

export interface BarContextDraft {
  readonly session: Name;
  readonly revision: string;
  readonly staff: Name;
  readonly kind: BarContextKind;
  readonly number: number;
  readonly measure: MeasureHead;
  readonly bar: BarView;
}

export const BAR_CONTEXT_METERS = [
  { beats: 2, unit: 4 },
  { beats: 3, unit: 4 },
  { beats: 4, unit: 4 },
  { beats: 6, unit: 8 },
  { beats: 9, unit: 8 },
  { beats: 12, unit: 8 },
] as const;

const clefBottom = {
  treble: 30,
  trebleOctaveDown: 30,
  bass: 18,
  bassOctaveDown: 18,
  alto: 24,
  tenor: 22,
} as const;

const isPitchedClef = (clef: unknown): clef is keyof typeof clefBottom =>
  typeof clef === "string" && Object.hasOwn(clefBottom, clef);
const isKey = (fifths: number | undefined): fifths is number =>
  fifths !== undefined && Number.isInteger(fifths) && fifths >= -7 && fifths <= 7;
const optionalFlag = (value: unknown) => value === undefined || value === true;

export function validBarContextFields(bar: BarView, head: MeasureHead, instrument: Instrument): boolean {
  const { meterEdit, keyEdit, clefEdit, explicitKey, explicitClef, inheritedKey, inheritedClef } = bar;
  return (
    (meterEdit === undefined || (!!head.meter && (meterEdit === "full" || meterEdit === "equalLength"))) &&
    optionalFlag(keyEdit) &&
    optionalFlag(clefEdit) &&
    optionalFlag(explicitKey) &&
    optionalFlag(explicitClef) &&
    (instrument.kind !== "percussion" || (!meterEdit && !keyEdit && !clefEdit)) &&
    (head.number > 1 && keyEdit && explicitKey ? isKey(inheritedKey) : inheritedKey === undefined) &&
    (head.number > 1 && clefEdit && explicitClef ? isPitchedClef(inheritedClef) : inheritedClef === undefined)
  );
}

export function barContextEligible(bar: BarView, head: MeasureHead, kind?: BarContextKind): boolean {
  const { meter } = head;
  const meterAvailable =
    (bar.meterEdit === "full" || bar.meterEdit === "equalLength") &&
    !!meter &&
    Number.isInteger(meter.beats) &&
    meter.beats > 0 &&
    Number.isInteger(meter.unit) &&
    meter.unit > 0;
  const key = bar.keyEdit === true && isKey(bar.writtenKey);
  const clef = bar.clefEdit === true && isPitchedClef(bar.clef);
  switch (kind) {
    case "meter":
      return meterAvailable && barContextMeterChoices(bar, head).some((meter) => !sameMeter(meter, head.meter));
    case "key":
      return key;
    case "clef":
      return clef;
    case undefined:
      return key || clef || (meterAvailable && barContextEligible(bar, head, "meter"));
    default:
      return false;
  }
}

export function isBarContextEdit(edit: Edit | undefined): edit is BarContextEdit {
  return (
    edit?.do === "setMeter" ||
    edit?.do === "setWrittenKey" ||
    edit?.do === "setClef" ||
    edit?.do === "removeWrittenKey" ||
    edit?.do === "removeClef"
  );
}

export function barContextName(kind: BarContextKind): string {
  return kind === "meter" ? "the time signature" : kind === "key" ? "the written key" : "the clef";
}

const sameMeter = (left: MeasureHead["meter"], right: MeasureHead["meter"]) =>
  left?.beats === right?.beats && left?.unit === right?.unit;

function nominal({ beats, unit }: NonNullable<MeasureHead["meter"]>): Fraction {
  return [BigInt(beats) * 4n, BigInt(unit)];
}

export function barContextMeterChoices(bar: BarView, measure: MeasureHead) {
  const meter = measure.meter;
  if (!meter || !bar.meterEdit || !Number.isInteger(meter.beats) || !Number.isInteger(meter.unit) || meter.unit <= 0)
    return [];
  return bar.meterEdit === "full"
    ? BAR_CONTEXT_METERS
    : BAR_CONTEXT_METERS.filter((choice) => compare(nominal(choice), nominal(meter)) === 0n);
}

/** Copies just one choice into an immutable named edit. A local no-op does not need an operation. */
export function barContextEdit(basis: BarContextDraft, choice: BarContextChoice): BarContextEdit | string {
  const { bar, measure, number, staff, kind } = basis;
  const target = { staff, at: Object.freeze({ measure: measure.measure, number }) };
  if (choice?.kind !== kind || !barContextEligible(bar, measure, kind))
    return "This change is unavailable at the current bar and staff.";

  if (choice.kind === "meter") {
    const { beats, unit } = choice;
    const meter = BAR_CONTEXT_METERS.find((option) => option.beats === beats && option.unit === unit);
    if (!meter) return "Choose a supported time signature.";
    if (sameMeter(measure.meter, meter)) return "The time signature is unchanged.";
    if (bar.meterEdit === "equalLength" && (!measure.meter || compare(nominal(measure.meter), nominal(meter)) !== 0n))
      return "Choose a time signature of the same length for this tempo.";
    return Object.freeze({ ...target, do: "setMeter", meter: Object.freeze({ ...meter }) });
  }
  if (choice.kind === "key") {
    if (choice.fifths === "inherit")
      return number > 1 && bar.explicitKey === true && isKey(bar.inheritedKey)
        ? Object.freeze({ ...target, do: "removeWrittenKey" })
        : "There is no written key change to remove at this bar.";
    if (!isKey(choice.fifths)) return "Choose a written key from seven flats to seven sharps.";
    if (choice.fifths === bar.writtenKey) return "The written key is unchanged.";
    return Object.freeze({ ...target, do: "setWrittenKey", fifths: choice.fifths });
  }
  if (choice.clef === "inherit")
    return number > 1 && bar.explicitClef === true && isPitchedClef(bar.inheritedClef)
      ? Object.freeze({ ...target, do: "removeClef" })
      : "There is no clef change to remove at this bar.";
  if (!isPitchedClef(choice.clef)) return "Choose a pitched clef.";
  if (choice.clef === bar.clef) return "The clef is unchanged.";
  return Object.freeze({ ...target, do: "setClef", clef: choice.clef });
}

const same = (left: unknown, right: unknown) => JSON.stringify(left) === JSON.stringify(right);

export function sameBarClipboard(left: Page["clipboard"], right: Page["clipboard"]): boolean {
  if (left == null || right == null) return left == null && right == null;
  return same(left, right);
}

function authoredTone({
  tieCandidate,
  transitionCandidate,
  tieMusicXmlIncomingLimited,
  tieMusicXmlOutgoingLimited,
  ...note
}: NoteView) {
  return note;
}

function sameMusicalEvent(left: Cell, right: Cell): boolean {
  if (left.kind !== "notes" || right.kind !== "notes") return same(left, right);
  const { notes, ...event } = left;
  const { notes: next, ...otherEvent } = right;
  // Candidates are generated for editing. Existing tie and transition endpoints are musical data.
  return same(event, otherEvent) && same(notes.map(authoredTone), next.map(authoredTone));
}

const SPACE_BASES = BASES.slice(2);

/** The visible space cannot cross the next written event or a quarter boundary. */
function projectedSpace(space: Extract<Cell, { kind: "space" }>, at: Fraction, boundary: Fraction, gapEnd: Fraction) {
  const { base, dots, tuplet } = space.value;
  if (dots !== 0) return false;
  const quarter: Fraction = [at[0] / at[1] + 1n, 1n];
  const limit = compare(quarter, gapEnd) < 0n ? quarter : gapEnd;
  const best = SPACE_BASES.find((base) => compare(writtenEnd(at, { base, dots: 0, tuplet: null }), limit) <= 0n);
  if (best) return base === best && tuplet === null && compare(writtenEnd(at, space.value), boundary) === 0n;
  // An unrepresentable sub-128th remainder uses a drawing placeholder.
  return (
    base === "hundredTwentyEighth" &&
    compare(boundary, limit) === 0n &&
    (tuplet === null || compare(writtenEnd(at, space.value), limit) === 0n)
  );
}

function sameContent(before: BarView, after: BarView, end: Fraction | null): boolean {
  if (!same(before.dynamics, after.dynamics)) return false;
  if (!end) return same(before.voices, after.voices);
  if (
    before.voices.length !== after.voices.length ||
    after.dynamics?.some(({ onset }) => compare(fraction(onset), end) >= 0n)
  )
    return false;

  return before.voices.every((old, i) => {
    const next = after.voices[i];
    if (!next || old.voice !== next.voice) return false;
    const events = old.cells.filter(({ kind }) => kind !== "space");
    const notes = new Set(events.flatMap((cell) => (cell.kind === "notes" ? cell.notes.map(({ note }) => note) : [])));
    let eventIndex = 0;
    let at: Fraction = [0n, 1n];
    let hasGap = false;
    for (const [index, cell] of next.cells.entries()) {
      if (compare(at, fraction(cell.onset)) !== 0n) return false;
      const following = next.cells[index + 1];
      const boundary = following ? fraction(following.onset) : end;
      const durationEnd = writtenEnd(at, cell.value);
      if (compare(boundary, at) <= 0n || compare(boundary, end) > 0n) return false;
      if (cell.kind === "space") {
        hasGap = true;
        const nextAttack = events[eventIndex];
        if (!projectedSpace(cell, at, boundary, nextAttack ? fraction(nextAttack.onset) : end)) return false;
      } else {
        const original = events[eventIndex++];
        if (!original || !sameMusicalEvent(original, cell) || compare(durationEnd, boundary) !== 0n) return false;
        if (
          cell.kind === "notes" &&
          compare(durationEnd, end) !== 0n &&
          cell.notes.some(({ tieTo }) => tieTo !== undefined && !notes.has(tieTo))
        )
          return false;
      }
      at = boundary;
    }
    return (
      eventIndex === events.length &&
      compare(at, end) === 0n &&
      next.hasGap === hasGap &&
      next.cellCount === next.cells.length
    );
  });
}

function sameOutside({ section, measure, number }: MeasureHead, next: MeasureHead): boolean {
  return section === next.section && measure === next.measure && number === next.number;
}

function sameGrid(before: Page, after: Page, edit: BarContextEdit, end: Fraction | null): boolean {
  const { measures, measureCount, tieEditingUnavailable } = before.score;
  if (
    measureCount !== after.score.measureCount ||
    measures.length !== after.score.measures.length ||
    tieEditingUnavailable !== after.score.tieEditingUnavailable ||
    !measures.some(({ measure, number }) => measure === edit.at.measure && number === edit.at.number)
  )
    return false;
  return measures.every((head, index) => {
    const next = after.score.measures[index];
    if (!next || !sameOutside(head, next)) return false;
    const target = edit.do === "setMeter" && head.measure === edit.at.measure;
    if (!sameMeter(target ? edit.meter : head.meter, next.meter)) return false;
    if (target && end) return next.actualLength === undefined || compare(fraction(next.actualLength), end) === 0n;
    return next.actualLength === head.actualLength;
  });
}

interface SignContext<T> {
  readonly value: T;
  readonly explicit: true | undefined;
  readonly inherited: T | undefined;
}

function keyOf(bar: BarView): SignContext<number> {
  return { value: bar.writtenKey, explicit: bar.explicitKey, inherited: bar.inheritedKey };
}

function clefOf(bar: BarView): SignContext<Clef> {
  return { value: bar.clef, explicit: bar.explicitClef, inherited: bar.inheritedClef };
}

/** The next explicit sign retains its effective value. Only its previous context changes. */
function signAfter<T>(before: SignContext<T>, value: T, editTarget: boolean, removed: boolean, first: boolean) {
  if (editTarget)
    return {
      value,
      explicit: removed ? undefined : true,
      inherited: removed || first ? undefined : (before.inherited ?? before.value),
    };
  return before.explicit ? { ...before, inherited: value } : { value, explicit: undefined, inherited: undefined };
}

const height = ({ step, octave }: Pitch) => octave * 7 + "CDEFGAB".indexOf(step);

function inKey(step: Pitch["step"], fifths: number): number {
  const order = fifths < 0 ? "BEADGCF" : "FCGDAEB";
  return order.indexOf(step) < Math.abs(fifths) ? Math.sign(fifths) : 0;
}

/** Changing a signature can respell an endpoint by one staff position. A
 * fretted endpoint may also fall back to the staff range at a MIDI limit.
 * Rust's authoritative read confirms the exact choices and transposition.
 */
function coversFrettedRange(before: BarView, after: BarView): boolean {
  const old = before.ladder;
  const next = after.ladder;
  const low = old[0];
  const high = old.at(-1);
  const first = next[0];
  const last = next.at(-1);
  if (!low || !high || !first || !last || (old.length > 3 && next.length < 3)) return false;
  return (
    (low.place === 0 || first.place === 0 || Math.abs(height(low.pitch) - height(first.pitch)) <= 1) &&
    (high.place === 8 || last.place === 8 || Math.abs(height(high.pitch) - height(last.pitch)) <= 1)
  );
}

function ladderAgrees(before: BarView, after: BarView, instrument: Instrument): boolean {
  if (before.clef === after.clef && before.writtenKey === after.writtenKey) return same(before.ladder, after.ladder);
  const { clef } = after;
  if (!isPitchedClef(clef) || !after.ladder.length) return false;
  if (instrument.kind === "fretted") {
    if (!coversFrettedRange(before, after)) return false;
  } else if (after.ladder.length !== 29 || after.ladder[0]?.place !== -10 || after.ladder.at(-1)?.place !== 18) {
    return false;
  }
  const bottom = clefBottom[clef];
  const bass = isStandardBass(instrument) ? instrument : null;
  return after.ladder.every(({ place, pitch }, index) => {
    const alteration = inKey(pitch.step, after.writtenKey);
    const endpoint = index === 0 || index === after.ladder.length - 1;
    let agreesWithKey = pitch.alteration === alteration;
    if (endpoint && bass) {
      // The exact bass tag attests an octave between written and sounding pitches.
      const low = bass.strings.at(-1)?.midi ?? 0;
      const high = (bass.strings[0]?.midi ?? 0) + bass.highestFret;
      const inKeySound = pitchMidi({ ...pitch, alteration }) - 12;
      agreesWithKey =
        inKeySound >= low && inKeySound <= high ? agreesWithKey : pitchMidi(pitch) - 12 === (index === 0 ? low : high);
    } else if (endpoint && instrument.kind === "fretted" && (instrument.capo > 0 || instrument.electricGuitar))
      agreesWithKey = true;
    return (
      place === height(pitch) - bottom && (index === 0 || place - 1 === after.ladder[index - 1]?.place) && agreesWithKey
    );
  });
}

export function barContextLaddersAgree(left: Page, right: Page): boolean {
  const ladders = (page: Page) =>
    page.score.parts
      .find(({ staves }) => staves.some(({ staff }) => staff === page.staff))
      ?.staves.find(({ staff }) => staff === page.staff)
      ?.bars.map(({ ladder }) => ladder);
  return same(ladders(left), ladders(right));
}

/** Adding or removing an explicit sign can cross the staff's limit on marks. */
function signAvailability(
  old: readonly BarView[],
  next: readonly BarView[],
  target: Name,
  flag: "keyEdit" | "clefEdit",
  explicit: "explicitKey" | "explicitClef",
  removing: boolean,
): (bar: BarView) => true | undefined {
  if (removing) return () => true;
  if (old.some((bar) => bar.measure === target && bar[explicit])) return (bar) => bar[flag];
  const reachedLimit = next.some((bar) => !bar[explicit] && bar[flag] === undefined);
  return (bar) => (reachedLimit && bar.measure !== target && !bar[explicit] ? undefined : bar[flag]);
}

function sameStaffBars(
  original: readonly BarView[],
  received: readonly BarView[],
  instrument: Instrument,
  edit: BarContextEdit | null,
  end: Fraction | null,
): boolean {
  let key: number | undefined;
  let clef: Clef | undefined;
  const keyEdit =
    edit?.do === "setWrittenKey" || edit?.do === "removeWrittenKey"
      ? signAvailability(original, received, edit.at.measure, "keyEdit", "explicitKey", edit.do === "removeWrittenKey")
      : (bar: BarView) => bar.keyEdit;
  const clefEdit =
    edit?.do === "setClef" || edit?.do === "removeClef"
      ? signAvailability(original, received, edit.at.measure, "clefEdit", "explicitClef", edit.do === "removeClef")
      : (bar: BarView) => bar.clefEdit;
  return (
    original.length === received.length &&
    original.every((bar, index) => {
      const next = received[index];
      const target = edit !== null && bar.measure === edit.at.measure;
      if (target && edit.do === "setWrittenKey") key = edit.fifths;
      if (target && edit.do === "setClef") clef = edit.clef;
      if (target && edit.do === "removeWrittenKey") key = bar.inheritedKey;
      if (target && edit.do === "removeClef") clef = bar.inheritedClef;
      const writtenKey =
        key === undefined
          ? keyOf(bar)
          : signAfter(keyOf(bar), key, target, target && edit.do === "removeWrittenKey", edit?.at.number === 1);
      const writtenClef =
        clef === undefined
          ? clefOf(bar)
          : signAfter(clefOf(bar), clef, target, target && edit.do === "removeClef", edit?.at.number === 1);
      if (!target && bar.explicitKey) key = undefined;
      if (!target && bar.explicitClef) clef = undefined;
      return (
        !!next &&
        next.measure === bar.measure &&
        next.meterEdit === bar.meterEdit &&
        next.keyEdit === keyEdit(bar) &&
        next.clefEdit === clefEdit(bar) &&
        same(keyOf(next), writtenKey) &&
        same(clefOf(next), writtenClef) &&
        ladderAgrees(bar, next, instrument) &&
        sameContent(bar, next, bar.measure === edit?.at.measure ? end : null)
      );
    })
  );
}

function resizedEnd(before: Page, edit: BarContextEdit): Fraction | null {
  if (edit.do !== "setMeter") return null;
  const old = before.score.measures.find(({ measure }) => measure === edit.at.measure)?.meter;
  const next = nominal(edit.meter);
  return old && compare(nominal(old), next) !== 0n ? next : null;
}

export function meterEnd(edit: BarContextEdit): Fraction | undefined {
  return edit.do === "setMeter" ? nominal(edit.meter) : undefined;
}

export function barContextDirty(page: Page): boolean | undefined {
  return page.project ? page.project.dirty : page.tabbed ? page.scratchDirty : undefined;
}

function provesDirtyState(before: Page, after: Page): boolean {
  if (!before.project && !before.tabbed) return true;
  const dirty = barContextDirty(after);
  // One effective edit cannot take a clean project to the same clean content.
  return dirty === true || (dirty === false && barContextDirty(before) === true);
}

/** Compares the edited region with the original bounded window. */
export function matchesBarContextProjection(
  before: Page,
  after: Page,
  edit: BarContextEdit,
  checkedClipboard = false,
): boolean {
  const origin = before.score.parts;
  const received = after.score.parts;
  const end = resizedEnd(before, edit);
  if (
    !provesDirtyState(before, after) ||
    !sameGrid(before, after, edit, end) ||
    !same(before.songMetadata, after.songMetadata) ||
    (!checkedClipboard && !sameBarClipboard(before.clipboard, after.clipboard)) ||
    before.constantQuarterTempo !== after.constantQuarterTempo ||
    before.staff !== after.staff ||
    after.staff !== edit.staff ||
    before.voice !== after.voice ||
    origin.length !== received.length
  )
    return false;
  return origin.every((part, index) => {
    const next = received[index];
    return (
      !!next &&
      next.part === part.part &&
      same(next.instrument, part.instrument) &&
      part.staves.length === next.staves.length &&
      part.staves.every(({ staff, bars }, staffIndex) => {
        const destination = next.staves[staffIndex];
        return (
          destination?.staff === staff &&
          sameStaffBars(
            bars,
            destination.bars,
            part.instrument,
            edit.do === "setMeter" || edit.staff === staff ? edit : null,
            end,
          )
        );
      })
    );
  });
}

function gcd(a: bigint, b: bigint): bigint {
  while (b !== 0n) [a, b] = [b, a % b];
  return a;
}

/** Meter changes may relabel the existing stops without changing their onsets. */
export function agreesWithBarBeat(stop: CaretStop, meter: MeasureHead["meter"]): boolean {
  const [offset, unit] = fraction(stop.onset);
  const numerator = offset * BigInt(meter?.unit ?? 4);
  const denominator = unit * 4n;
  const divisor = gcd(numerator, denominator);
  const counted = numerator / divisor;
  const whole = denominator / divisor;
  // Rust falls back to the exact onset if the rational or its signed divisor cannot represent the beat.
  if (counted > 9223372036854775807n || whole > 9223372036854775807n) return stop.beat === stop.onset;
  const beat = counted / whole + 1n;
  const remainder = counted % whole;
  return stop.beat === (remainder === 0n ? String(beat) : `${beat} ${remainder}/${whole}`);
}

export function matchesBarContextCaret(page: Page, point: CaretStop, edit: BarContextEdit): boolean {
  const placed = page.stops[page.caret];
  if (!placed || placed.measure !== point.measure || placed.number !== point.number) return false;
  if (placed.event === point.event && placed.onset === point.onset) return true;
  const end = meterEnd(edit);
  return (
    end !== undefined &&
    point.event === null &&
    compare(fraction(point.onset), end) >= 0n &&
    page.caret === page.stops.findLastIndex(({ measure }) => measure === point.measure)
  );
}
