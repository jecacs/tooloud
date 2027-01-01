import {
  type BarView,
  type Cell,
  hasValidStandardBassClaim,
  type Instrument,
  isSingleNoteArticulation,
  type MeasureHead,
  type NoteView,
  type Pitch,
  type StaffView,
  validScoreBends,
  validScoreFrettedTechniques,
  type WrittenValue,
} from "@too-loud/notation-adapter";
import { integer } from "../playback/practice.ts";
import { CallError } from "../session/port.ts";
import {
  type Page,
  type PageRequest,
  PROJECT_REPLY_MS,
  type ProjectResult,
  type RestoreVersionCall,
  type RestoreVersionResult,
} from "../session/protocol.ts";
import { validBarContextFields } from "./bar-context.ts";
import { DYNAMICS } from "./dynamics.ts";
import { validRepeatWindow } from "./repeats.ts";
import type { RestoreSelection } from "./saved-versions.ts";
import { validTransitionProjection } from "./transitions.ts";
import { eligibleTremoloBarAttack } from "./tremolo-bar.ts";
import { pitchMidi, validPitch } from "./tuning.ts";

const MAX_RESTORE_BARS = 16;

/** Binds the confirmed selection and the live managed project to a single bounded page. */
export function restoreVersionCall(
  selection: RestoreSelection,
  id: string,
  operation: string,
  page: PageRequest,
): RestoreVersionCall {
  if (!Number.isSafeInteger(page.count) || page.count < 1) throw new RangeError("Restore needs at least one bar.");
  const { step, caret } = page;
  return Object.freeze({
    action: "restoreVersion",
    session: selection.session,
    id,
    revision: selection.revision,
    operation,
    source: selection.source.id,
    head: selection.head,
    page: Object.freeze({
      ...page,
      count: Math.min(page.count, MAX_RESTORE_BARS),
      step: Object.freeze({ ...step, tuplet: step.tuplet && Object.freeze({ ...step.tuplet }) }),
      caret: caret && Object.freeze({ ...caret }),
    }),
  });
}

type RestoreOpening = Pick<Page, "lastOperation" | "tabbed">;
type PageCheck = (page: Page) => boolean;
const MAX_REVISION = 18446744073709551615n;
const decimal = /^(0|[1-9]\d{0,19})$/u;
const operationId = /^(?!0{32})[0-9a-f]{32}$/u;

function revision(value: unknown): bigint | null {
  if (typeof value !== "string" || !decimal.test(value)) return null;
  const parsed = BigInt(value);
  return parsed <= MAX_REVISION ? parsed : null;
}

const exactOnset = /^(0|[1-9]\d{0,18})(?:\/[1-9]\d{0,19})?$/u;
const bases = new Set([
  "whole",
  "half",
  "quarter",
  "eighth",
  "sixteenth",
  "thirtySecond",
  "sixtyFourth",
  "hundredTwentyEighth",
]);
const clefs = new Set(["treble", "bass", "alto", "tenor", "trebleOctaveDown", "bassOctaveDown", "percussion"]);
const articulations = new Set(["dead", "staccato", "accent", "heavyAccent", "tenuto"]);

const named = (value: unknown) => typeof value === "string" && value.length > 0;
const onset = (value: unknown) => typeof value === "string" && exactOnset.test(value);
const optionalBoolean = (value: unknown) => value === undefined || typeof value === "boolean";

function projectedArray<T>(values: readonly T[], check: (value: T, index: number) => boolean): boolean {
  if (!Array.isArray(values)) return false;
  for (const [index, value] of values.entries()) {
    if (!check(value, index)) return false;
  }
  return true;
}

function projectedPitch(pitch: Pitch | null): boolean {
  return typeof pitch?.step === "string" && validPitch(pitch, "sounding");
}

function projectedInstrument(instrument: Instrument): boolean {
  if (!hasValidStandardBassClaim(instrument)) return false;
  if (instrument?.kind === "pitched" || instrument?.kind === "percussion") return true;
  return (
    instrument?.kind === "fretted" &&
    integer(instrument.highestFret, 0, 255) &&
    integer(instrument.capo, 0, instrument.highestFret) &&
    optionalBoolean(instrument.electricGuitar) &&
    Array.isArray(instrument.strings) &&
    integer(instrument.strings.length, 1, 255) &&
    projectedArray(
      instrument.strings,
      ({ string, open, midi }, index) => string === index + 1 && projectedPitch(open) && midi === pitchMidi(open),
    )
  );
}

function projectedValue(value: WrittenValue): boolean {
  if (!value || !bases.has(value.base) || !integer(value.dots, 0, 4)) return false;
  const { tuplet } = value;
  return (
    tuplet === null ||
    (!!tuplet &&
      integer(tuplet.actual, 1, 65_535) &&
      integer(tuplet.normal, 1, 65_535) &&
      tuplet.actual !== tuplet.normal)
  );
}

function projectedNote(note: NoteView, instrument: Instrument): boolean {
  if (!note || !named(note.note)) return false;
  const { written, sounding, midi, stop, percussion, diagnostics, tieFrom, tieTo, tieCandidate, articulation } = note;
  return (
    (written === null || projectedPitch(written)) &&
    (sounding === null || projectedPitch(sounding)) &&
    (midi === null || integer(midi, 0, 127)) &&
    (stop === null || (!!stop && integer(stop.string, 1, 255) && integer(stop.fret, 0, 255))) &&
    (percussion === null || typeof percussion === "string") &&
    projectedArray(diagnostics, (diagnostic) => typeof diagnostic === "string") &&
    (tieFrom === undefined || named(tieFrom)) &&
    (tieTo === undefined || named(tieTo)) &&
    (tieCandidate === undefined || named(tieCandidate)) &&
    (note.tieMusicXmlIncomingLimited === undefined ||
      (note.tieMusicXmlIncomingLimited === true && stop !== null && tieFrom !== undefined)) &&
    (note.tieMusicXmlOutgoingLimited === undefined ||
      (note.tieMusicXmlOutgoingLimited === true &&
        stop !== null &&
        (tieTo !== undefined || tieCandidate !== undefined))) &&
    (note.tieEndpoint === undefined ||
      (note.tieEndpoint === true &&
        tieFrom === undefined &&
        tieTo === undefined &&
        tieCandidate === undefined &&
        note.vibrato === undefined)) &&
    (articulation === undefined || articulations.has(articulation) || isSingleNoteArticulation(articulation)) &&
    (note.vibrato === undefined ||
      ((note.vibrato === "slight" || note.vibrato === "wide") &&
        instrument.kind === "fretted" &&
        stop !== null &&
        stop.string <= instrument.strings.length &&
        percussion === null &&
        !tieFrom &&
        !tieTo &&
        !articulation &&
        !note.letRing &&
        !note.palmMute)) &&
    optionalBoolean(note.letRing) &&
    optionalBoolean(note.palmMute)
  );
}

function projectedCell(cell: Cell, instrument: Instrument): boolean {
  if (!cell || !onset(cell.onset) || !projectedValue(cell.value)) return false;
  const marked = Object.hasOwn(cell, "tremoloBarVibrato");
  if (cell.kind === "space") return !marked;
  if (!named(cell.event)) return false;
  return (
    (cell.kind === "rest" && !marked) ||
    (cell.kind === "notes" &&
      Array.isArray(cell.notes) &&
      integer(cell.notes.length, 1, 128) &&
      projectedArray(cell.notes, (note) => projectedNote(note, instrument)) &&
      (!marked ||
        ((cell.tremoloBarVibrato === "slight" || cell.tremoloBarVibrato === "wide") &&
          eligibleTremoloBarAttack(cell.notes, instrument))))
  );
}

function projectedBar(bar: BarView, head: MeasureHead, instrument: Instrument): boolean {
  if (
    bar?.measure !== head.measure ||
    !validBarContextFields(bar, head, instrument) ||
    !clefs.has(bar.clef) ||
    !integer(bar.writtenKey, -7, 7) ||
    !projectedArray(bar.ladder, ({ place, pitch }) => Number.isSafeInteger(place) && projectedPitch(pitch)) ||
    !Array.isArray(bar.voices) ||
    bar.voices.length > 255
  ) {
    return false;
  }
  const voices = new Set<number>();
  for (const { voice, cells, cellCount, hasGap } of bar.voices) {
    if (
      !integer(voice, 1, 255) ||
      voices.has(voice) ||
      !projectedArray<Cell>(cells, (cell) => projectedCell(cell, instrument)) ||
      (cellCount !== undefined && !integer(cellCount, 0, Number.MAX_SAFE_INTEGER)) ||
      !optionalBoolean(hasGap)
    ) {
      return false;
    }
    voices.add(voice);
  }
  return (
    bar.dynamics === undefined ||
    projectedArray(
      bar.dynamics,
      ({ onset: at, voice, level }) =>
        onset(at) && (voice === null || integer(voice, 1, 255)) && DYNAMICS.some(([mark]) => mark === level),
    )
  );
}

/** On a clipped page the first predecessor may be outside the window. */
function projectedBarContext(staff: StaffView, grid: readonly BarView[]): boolean {
  const keys = staff.bars.some(({ keyEdit }) => keyEdit);
  const clefs = staff.bars.some(({ clefEdit }) => clefEdit);
  return staff.bars.every((bar, index) => {
    if (bar.meterEdit !== grid[index]?.meterEdit) return false;
    const previous = staff.bars[index - 1];
    if (!previous) return true;
    return (
      (!keys ||
        (bar.explicitKey ? bar.inheritedKey === previous.writtenKey : bar.writtenKey === previous.writtenKey)) &&
      (!clefs || (bar.explicitClef ? bar.inheritedClef === previous.clef : bar.clef === previous.clef))
    );
  });
}

function stopsBelongToLane(page: Page, lane: StaffView): boolean {
  const bars = new Map<string, { readonly number: number; readonly cells: readonly Cell[] }>();
  for (const [index, measure] of page.score.measures.entries()) {
    const active = lane.bars[index]?.voices.find(({ voice }) => voice === page.voice);
    if (!active?.cells.length) return false;
    bars.set(measure.measure, { number: measure.number, cells: active.cells });
  }
  return projectedArray(page.stops, (stop) => {
    const found = bars.get(stop.measure);
    const cell = found?.cells[stop.cell];
    if (
      !cell ||
      !Number.isSafeInteger(stop.cell) ||
      found?.number !== stop.number ||
      !onset(stop.onset) ||
      !named(stop.beat) ||
      typeof stop.within !== "number" ||
      !(stop.within >= 0 && stop.within < 1)
    ) {
      return false;
    }
    return cell.kind === "space"
      ? stop.event === null && (stop.within === 0) === (stop.onset === cell.onset)
      : stop.event === cell.event && stop.onset === cell.onset && stop.within === 0;
  });
}

/** Check the visible window once before it can reach either editor readouts or the renderer. */
function validProjection(page: Page): boolean {
  const { score, staff, voice, songMetadata, constantQuarterTempo } = page;
  const first = score.measures[0]?.number;
  if (
    !named(staff) ||
    !integer(voice, 1, 255) ||
    first === undefined ||
    !integer(first, 1, Number.MAX_SAFE_INTEGER) ||
    !Number.isSafeInteger(score.measureCount) ||
    score.measures.length > MAX_RESTORE_BARS ||
    first + score.measures.length - 1 > score.measureCount ||
    !integer(score.parts.length, 1, 256) ||
    !optionalBoolean(score.tieEditingUnavailable) ||
    (songMetadata !== undefined &&
      (!songMetadata ||
        typeof songMetadata.title !== "string" ||
        typeof songMetadata.artist !== "string" ||
        typeof songMetadata.author !== "string")) ||
    (constantQuarterTempo != null && !onset(constantQuarterTempo))
  ) {
    return false;
  }

  const names = new Set<string>();
  for (const [index, { measure, number, meter, section }] of score.measures.entries()) {
    if (
      !named(measure) ||
      names.has(measure) ||
      number !== first + index ||
      (meter !== null && (!meter || !integer(meter.beats, 1, 255) || !integer(meter.unit, 1, 255))) ||
      (section !== undefined && typeof section !== "string")
    ) {
      return false;
    }
    names.add(measure);
  }

  if (!validRepeatWindow(score)) return false;

  let lane: StaffView | undefined;
  const grid = score.parts[0]?.staves[0]?.bars ?? [];
  for (const { part, instrument, staves } of score.parts) {
    if (
      !named(part) ||
      names.has(part) ||
      !projectedInstrument(instrument) ||
      !Array.isArray(staves) ||
      !integer(staves.length, 0, 32)
    )
      return false;
    names.add(part);
    const projected: readonly StaffView[] = staves;
    for (const own of projected) {
      if (
        !named(own?.staff) ||
        names.has(own.staff) ||
        !Array.isArray(own.bars) ||
        own.bars.length !== score.measures.length ||
        !projectedArray(own.bars, (bar, index) => {
          const head = score.measures[index];
          return head !== undefined && projectedBar(bar, head, instrument);
        }) ||
        !projectedBarContext(own, grid)
      ) {
        return false;
      }
      names.add(own.staff);
      if (own.staff === staff) lane = own;
    }
  }
  return (
    lane !== undefined &&
    stopsBelongToLane(page, lane) &&
    validTransitionProjection(page) &&
    validScoreBends(score) &&
    validScoreFrettedTechniques(score)
  );
}

export function validProjectedTransaction(session: string, value: unknown): boolean {
  const prefix = `${session}t`;
  return typeof value === "string" && value.startsWith(prefix) && (revision(value.slice(prefix.length)) ?? 0n) > 0n;
}

/** Rejects malformed nested projections before either a local edit or Restore installs them. */
export function validProjectedPage(page: Page): boolean {
  try {
    return validProjection(page);
  } catch {
    return false;
  }
}

/** Verifies the exact receipt independently of the current projection returned with it. */
export function checkedRestoreReply(
  request: RestoreVersionCall,
  opening: RestoreOpening,
  received: ProjectResult,
  validPage: PageCheck,
): RestoreVersionResult | null {
  try {
    if (
      received.kind !== "restored" ||
      received.session !== request.session ||
      received.id !== request.id ||
      received.source !== request.source ||
      received.head !== request.head
    ) {
      return null;
    }
    const { reply, page } = received;
    if (reply.result !== "done" || reply.operation !== request.operation) return null;
    const expected = revision(request.revision);
    const accepted = revision(reply.revision);
    const current = revision(page.score.revision);
    if (expected === null || accepted === null || current === null || current < accepted) return null;
    const { change } = reply;
    let lastOperation = opening.lastOperation;
    if (change.kind === "edited") {
      if (
        accepted !== expected + 1n ||
        !validProjectedTransaction(request.session, change.transaction) ||
        !Array.isArray(change.notes) ||
        change.notes.length !== 0 ||
        !Array.isArray(change.events) ||
        change.events.length !== 0
      ) {
        return null;
      }
      lastOperation = request.operation;
    } else if (change.kind !== "unchanged" || accepted !== expected || Object.keys(change).length !== 1) {
      return null;
    }
    return page.score.session === request.session &&
      page.project?.id === request.id &&
      typeof page.project.dirty === "boolean" &&
      page.tabbed === opening.tabbed &&
      (current > accepted
        ? typeof page.lastOperation === "string" && operationId.test(page.lastOperation)
        : page.lastOperation === lastOperation) &&
      validPage(page) &&
      validProjectedPage(page)
      ? received
      : null;
  } catch {
    // Malformed nested data carries no evidence of acceptance.
    return null;
  }
}

const LOST_AUTHORITY = new Set(["projectUncertain", "closedSession", "sessionUnavailable", "projectUnavailable"]);
// The host checks a retained exact receipt before these checks. Revision and head only advance.
const FINAL_REFUSAL = new Set(["staleRevision", "staleSavedHead", "operationConflict"]);
const KNOWN_REFUSAL = new Set([
  "badCall",
  "badOnset",
  "badOperation",
  "badProjectId",
  "badRevision",
  "badSavedVersion",
  "badValue",
  "noScore",
  "projectStorageFailed",
  "projectUnsupported",
  "recoveryPending",
  "savedComparisonTooLarge",
  "savedHistoryRecoveryPending",
  "savedHistoryUnavailable",
  "savedHistoryMediaUnsupported",
  "savedHistoryReadFailed",
  "unknownName",
  "unknownSavedVersion",
  "unknownVoice",
]);

export type RestoreAttemptState =
  | { readonly kind: "idle" | "checking" | "retired" }
  | { readonly kind: "unknown"; readonly canCheck: boolean }
  | { readonly kind: "accepted"; readonly result: RestoreVersionResult }
  | { readonly kind: "refused" | "unavailable"; readonly error: CallError };

interface Attempt {
  timer: ReturnType<typeof setTimeout> | undefined;
  readonly release: () => void;
}

type RestoreProjectCall = (request: RestoreVersionCall) => Promise<ProjectResult>;

/** A single confirmed write owned by the Editor. Its waits do not own the transport replies. */
export class PendingRestore {
  readonly request: RestoreVersionCall;
  readonly #opening: RestoreOpening;
  readonly #validPage: PageCheck;
  readonly #changed: (state: RestoreAttemptState) => void;
  readonly #attempts = new Set<Attempt>();
  #state: RestoreAttemptState = { kind: "idle" };
  #ambiguous = false;

  constructor(
    request: RestoreVersionCall,
    opening: RestoreOpening,
    validPage: PageCheck,
    changed: (state: RestoreAttemptState) => void,
  ) {
    this.request = request;
    const { lastOperation, tabbed } = opening;
    this.#opening = tabbed ? { lastOperation, tabbed } : { lastOperation };
    this.#validPage = validPage;
    this.#changed = changed;
  }

  state(): RestoreAttemptState {
    return this.#state;
  }

  send(call: RestoreProjectCall): Promise<void> {
    const state = this.#state;
    if (!(state.kind === "idle" || (state.kind === "unknown" && state.canCheck))) return Promise.resolve();
    return new Promise((release) => {
      const attempt: Attempt = {
        release,
        timer: setTimeout(() => {
          this.#endWait(attempt);
          this.#unknown();
        }, PROJECT_REPLY_MS),
      };
      this.#attempts.add(attempt);
      this.#publish({ kind: "checking" });
      if (this.#attempts.has(attempt)) void this.#receive(attempt, call);
    });
  }

  retire(): void {
    this.#finish({ kind: "retired" });
  }

  async #receive(attempt: Attempt, call: RestoreProjectCall): Promise<void> {
    let result: RestoreVersionResult | null = null;
    let error: CallError | undefined;
    try {
      const answer = await call(this.request);
      if (!this.#attempts.has(attempt)) return;
      result = checkedRestoreReply(this.request, this.#opening, answer, this.#validPage);
    } catch (failure) {
      if (failure instanceof CallError) error = failure;
    }
    if (!this.#attempts.delete(attempt)) return;
    this.#endWait(attempt);
    if (result) {
      this.#finish({ kind: "accepted", result });
    } else if (error && LOST_AUTHORITY.has(error.reason)) {
      this.#finish({ kind: "unavailable", error });
    } else if (error && FINAL_REFUSAL.has(error.reason)) {
      this.#finish({ kind: "refused", error });
    } else if (error && KNOWN_REFUSAL.has(error.reason)) {
      // A transient refusal on one attempt cannot settle an earlier unresolved write.
      if (this.#attempts.size === 0 && !this.#ambiguous) this.#finish({ kind: "refused", error });
      else this.#unknown();
    } else {
      this.#ambiguous = true;
      this.#unknown();
    }
  }

  #unknown(): void {
    if ([...this.#attempts].some((attempt) => attempt.timer !== undefined)) return;
    this.#publish({ kind: "unknown", canCheck: this.#attempts.size < 2 });
  }

  #publish(state: RestoreAttemptState): void {
    this.#state = state;
    this.#changed(state);
  }

  #finish(state: RestoreAttemptState): void {
    for (const attempt of this.#attempts) this.#endWait(attempt);
    this.#attempts.clear();
    this.#publish(state);
  }

  #endWait(attempt: Attempt): void {
    if (attempt.timer === undefined) return;
    clearTimeout(attempt.timer);
    attempt.timer = undefined;
    attempt.release();
  }
}
