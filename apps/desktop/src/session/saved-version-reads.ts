import {
  isBeatText,
  isBend,
  isPickStroke,
  isSingleNoteArticulation,
  isTransitionKind,
  type NoteBase,
  type Pitch,
  validHarmonicView,
  validPickingDuration,
  type WrittenValue,
} from "@too-loud/notation-adapter";
import { bendPeak } from "../editor/bend.ts";
import { validPitch } from "../editor/tuning.ts";
import { CallError } from "./port.ts";
import {
  PROJECT_REPLY_MS,
  type SavedChange,
  type SavedChanges,
  type SavedEventFacts,
  type SavedNoteFacts,
  type SavedVersionCall,
  type SavedVersionComparison,
  type SavedVersionList,
  type SessionPort,
} from "./protocol.ts";

export const SAVED_VERSION_PAGE_SIZE = 20;
const SAMPLE_SIZE = 32;
// Each changed entity occupies at least one byte in the host's two source records.
const MAX_CHANGES = 1024 * 1024;
const MAX_I64 = 9223372036854775807n;
const MAX_U64 = 18446744073709551615n;
const VERSION_ID = /^(?!0{32})[0-9a-f]{32}(?!0{16})[0-7][0-9a-f]{15}$/;
const ENTITY_ID = /^(?!0{32})[0-9a-f]{32}$/;
const ONSET = /^(0|[1-9]\d{0,18})(?:\/([1-9]\d{0,19}))?$/;
const WRITTEN_BASES: ReadonlySet<unknown> = new Set<NoteBase>([
  "whole",
  "half",
  "quarter",
  "eighth",
  "sixteenth",
  "thirtySecond",
  "sixtyFourth",
  "hundredTwentyEighth",
]);
type RecordValue = Record<string, unknown>;
type SavedVersionReply = SavedVersionList | SavedVersionComparison;

function record(value: unknown): value is RecordValue {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function integer(value: unknown, min: number, max: number): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= min && value <= max;
}

function entity(value: unknown): value is string {
  return typeof value === "string" && value.length === 32 && ENTITY_ID.test(value);
}

function version(value: unknown): value is string {
  return typeof value === "string" && value.length === 48 && VERSION_ID.test(value);
}

function inHistory(value: unknown, head: string): value is string {
  return version(value) && value.slice(0, 32) === head.slice(0, 32) && value <= head;
}

function onset(value: unknown): boolean {
  if (typeof value !== "string" || value.length > 40 || value.trim() !== value) return false;
  const match = ONSET.exec(value);
  if (!match?.[1]) return false;
  const numerator = BigInt(match[1]);
  if (numerator > MAX_I64) return false;
  if (!match[2]) return true;
  const denominator = BigInt(match[2]);
  if (denominator < 2n || denominator > MAX_U64 || numerator === 0n) return false;
  let a = numerator;
  let b = denominator;
  while (b !== 0n) [a, b] = [b, a % b];
  return a === 1n;
}

function writtenValue(value: unknown): value is WrittenValue {
  if (!record(value) || Object.keys(value).length !== 3) return false;
  const { base, dots, tuplet } = value;
  return (
    WRITTEN_BASES.has(base) &&
    integer(dots, 0, 4) &&
    (tuplet === null ||
      (record(tuplet) &&
        Object.keys(tuplet).length === 2 &&
        integer(tuplet.actual, 1, 65535) &&
        integer(tuplet.normal, 1, 65535) &&
        tuplet.actual !== tuplet.normal))
  );
}

function location(value: RecordValue): value is RecordValue & { readonly value: WrittenValue } {
  return (
    entity(value.staff) &&
    entity(value.measure) &&
    integer(value.bar, 1, Number.MAX_SAFE_INTEGER) &&
    integer(value.voice, 1, 255) &&
    onset(value.onset) &&
    writtenValue(value.value)
  );
}

function pitch(value: unknown): value is Pitch {
  return (
    record(value) &&
    Object.keys(value).length === 3 &&
    typeof value.step === "string" &&
    integer(value.alteration, -2, 2) &&
    integer(value.octave, -128, 127) &&
    validPitch(value as unknown as Pitch, "sounding")
  );
}

function noteFacts(value: unknown): value is SavedNoteFacts {
  if (!record(value) || "beatText" in value || !location(value)) return false;
  const hasBend = Object.hasOwn(value, "bend");
  const hasArticulation = Object.hasOwn(value, "articulation");
  const hasHarmonic = Object.hasOwn(value, "harmonic");
  if (Object.keys(value).length !== 12 + Number(hasBend) + Number(hasArticulation) + Number(hasHarmonic)) return false;
  const { stop, written, writtenOverride, midi, bend, articulation, harmonic } = value;
  return (
    entity(value.part) &&
    entity(value.event) &&
    (written === null || pitch(written)) &&
    (writtenOverride === null || (written !== null && pitch(writtenOverride))) &&
    (stop === null ||
      (record(stop) && Object.keys(stop).length === 2 && integer(stop.string, 1, 255) && integer(stop.fret, 0, 255))) &&
    (written !== null ? integer(midi, 0, 127) : stop === null && (midi === null || integer(midi, 0, 127))) &&
    (hasArticulation
      ? !hasBend &&
        isSingleNoteArticulation(articulation) &&
        written !== null &&
        integer(midi, 0, 127) &&
        record(stop) &&
        integer(stop.fret, 0, midi) &&
        hasHarmonic === (articulation === "naturalHarmonic" || articulation === "artificialHarmonic") &&
        validHarmonicView(articulation, midi, stop.fret, 255, harmonic) &&
        validPickingDuration(articulation, value.value)
      : !hasHarmonic) &&
    (!hasBend ||
      (written !== null &&
        record(stop) &&
        integer(stop.fret, 1, 255) &&
        typeof midi === "number" &&
        isBend(bend) &&
        midi + bendPeak(bend) / 2 <= 127))
  );
}

function eventFacts(value: unknown): value is SavedEventFacts {
  if (!record(value) || !location(value) || !integer(value.noteCount, 0, 128)) return false;
  const { beatText, pickStroke, tremoloBarVibrato } = value;
  const hasBeatText = Object.hasOwn(value, "beatText");
  const hasPickStroke = Object.hasOwn(value, "pickStroke");
  const hasBarVibrato = Object.hasOwn(value, "tremoloBarVibrato");
  return (
    Object.keys(value).length === 7 + Number(hasPickStroke) + Number(hasBarVibrato) + Number(hasBeatText) &&
    (!("beatText" in value) || (hasBeatText && value.noteCount > 0 && isBeatText(beatText))) &&
    (!hasPickStroke || (value.noteCount > 0 && isPickStroke(pickStroke))) &&
    (!hasBarVibrato || (value.noteCount > 0 && (tremoloBarVibrato === "slight" || tremoloBarVibrato === "wide")))
  );
}

function entityRow(row: RecordValue): string | null {
  return Object.keys(row).length === 3 && entity(row.id) ? row.id : null;
}

function transitionRow(row: RecordValue): string | null {
  const { from, to, before, after } = row;
  return Object.keys(row).length === 4 && entity(from) && entity(to) && from !== to && before !== after
    ? from + to
    : null;
}

function changes<T, Row = SavedChange<T>>(
  value: unknown,
  facts: (fact: unknown) => fact is T,
  rowKey: (row: RecordValue) => string | null = entityRow,
): value is SavedChanges<T, Row> {
  if (!record(value) || Object.keys(value).length !== 5) return false;
  const { added, removed, changed, omitted, sample } = value;
  if (
    !integer(added, 0, MAX_CHANGES) ||
    !integer(removed, 0, MAX_CHANGES) ||
    !integer(changed, 0, MAX_CHANGES) ||
    !integer(omitted, 0, MAX_CHANGES) ||
    !Array.isArray(sample)
  ) {
    return false;
  }
  const total = added + removed + changed;
  if (total > MAX_CHANGES || sample.length !== Math.min(total, SAMPLE_SIZE) || omitted !== total - sample.length)
    return false;

  let previous = "";
  const remaining = { added, removed, changed };
  for (const row of sample) {
    const key = record(row) ? rowKey(row) : null;
    if (key === null || key <= previous) return false;
    previous = key;
    const { before, after } = row;
    if ((before !== null && !facts(before)) || (after !== null && !facts(after))) return false;
    if (before === null && after === null) return false;
    const kind = before === null ? "added" : after === null ? "removed" : "changed";
    remaining[kind] -= 1;
    if (remaining[kind] < 0) return false;
  }
  return true;
}

function listReply(call: Extract<SavedVersionCall, { action: "listVersions" }>, value: RecordValue): boolean {
  const { head, cursor, versions, nextCursor } = value;
  if (
    value.kind !== "versions" ||
    Object.keys(value).length !== 7 ||
    cursor !== (call.cursor ?? null) ||
    (call.head !== undefined && call.head !== head) ||
    !Array.isArray(versions) ||
    versions.length > SAVED_VERSION_PAGE_SIZE
  ) {
    return false;
  }
  if (head === null) return cursor === null && nextCursor === null && versions.length === 0;
  if (!version(head) || (cursor !== null && !inHistory(cursor, head))) return false;

  let last = cursor;
  for (const id of versions) {
    if (!inHistory(id, head) || (last !== null && id <= last)) return false;
    last = id;
  }
  return last === head ? nextCursor === null : versions.length === SAVED_VERSION_PAGE_SIZE && nextCursor === last;
}

function comparisonReply(call: Extract<SavedVersionCall, { action: "compareVersions" }>, value: RecordValue): boolean {
  const {
    head,
    before,
    after,
    notes,
    events,
    transitions,
    scoreChanged,
    timelineChanged,
    mediaChanged,
    songMetadataChanged,
  } = value;
  const hasTransitions = Object.hasOwn(value, "transitions");
  if (
    value.kind !== "versionComparison" ||
    Object.keys(value).length !== (hasTransitions ? 14 : 13) ||
    !version(head) ||
    call.head !== head ||
    call.before !== before ||
    call.after !== after ||
    !inHistory(before, head) ||
    !inHistory(after, head) ||
    typeof scoreChanged !== "boolean" ||
    typeof timelineChanged !== "boolean" ||
    typeof mediaChanged !== "boolean" ||
    typeof songMetadataChanged !== "boolean" ||
    !changes(notes, noteFacts) ||
    !changes(events, eventFacts)
  ) {
    return false;
  }
  if (
    hasTransitions &&
    (!scoreChanged ||
      !changes(transitions, isTransitionKind, transitionRow) ||
      transitions.added + transitions.removed + transitions.changed === 0)
  )
    return false;
  const ordinaryChanges = notes.added + notes.removed + notes.changed + events.added + events.removed + events.changed;
  const unchanged = !scoreChanged && !timelineChanged && !mediaChanged && !songMetadataChanged && ordinaryChanges === 0;
  return value.unchanged === unchanged && (before !== after || unchanged);
}

/** Check the complete, bounded host projection before it enters panel state. */
export function checkedSavedVersionReply(call: SavedVersionCall, value: unknown): SavedVersionReply | null {
  if (!record(value) || value.session !== call.session || value.revision !== call.revision) return null;
  const matches = call.action === "listVersions" ? listReply(call, value) : comparisonReply(call, value);
  return matches ? (value as unknown as SavedVersionReply) : null;
}

type ReadResult =
  | SavedVersionReply
  | { readonly kind: "retired" }
  | { readonly kind: "error"; readonly message: string; readonly invalidate?: true };

const RETIRED = { kind: "retired" } as const;
const FAILED = "Saved history could not be read.";
export const SAVED_HISTORY_TIMEOUT = "Saved history could not be read in time.";
const TIMED_OUT = { kind: "error", message: SAVED_HISTORY_TIMEOUT } as const;
const COMPARISON_LIMIT_MESSAGES = new Set([
  "These Saves exceed the 2 MiB combined stored snapshot limit for comparison.",
  "The comparison detail exceeds the 64 KiB local reply limit.",
]);
const READ_ERRORS: Readonly<Record<string, string>> = {
  badSavedVersion: "The Save selection or continuation is invalid.",
  unknownSavedVersion: "The requested Save is unavailable in this project.",
  staleSavedHead: "The latest Save changed. Refresh the list of Saves.",
  staleRevision: "The working score changed. Refresh the list of Saves.",
  closedSession: "The project is closed.",
  savedHistoryUnavailable: "Saved history requires an available managed project.",
  savedHistoryRecoveryPending: "Finish the project's pending recovery decision.",
  savedHistoryMediaUnsupported: "Saved score review is available for projects without original media or audio tracks.",
  savedComparisonTooLarge: "These Saves exceed the local score comparison limit.",
};

function readError(error: unknown): ReadResult {
  const reason = error instanceof CallError ? error.reason : "";
  if (
    error instanceof CallError &&
    reason === "savedComparisonTooLarge" &&
    COMPARISON_LIMIT_MESSAGES.has(error.message)
  ) {
    return { kind: "error", message: error.message };
  }
  const message = Object.hasOwn(READ_ERRORS, reason) ? (READ_ERRORS[reason] ?? FAILED) : FAILED;
  return reason === "staleSavedHead" || reason === "staleRevision" || reason === "closedSession"
    ? { kind: "error", message, invalidate: true }
    : { kind: "error", message };
}

type ProjectPort = Pick<SessionPort, "project">;
interface ReadIntent {
  readonly call: SavedVersionCall;
  readonly unavailable: () => typeof RETIRED | typeof TIMED_OUT | undefined;
  readonly finish: (reply: ReadResult) => void;
}

/** One occupied transport slot and one replaceable waiting intent per window port. */
export class SavedVersionReads {
  readonly #project: ProjectPort;
  #busy = false;
  #active: ReadIntent | null = null;
  #pending: ReadIntent | null = null;

  constructor(port: ProjectPort) {
    this.#project = port;
  }

  async read(
    call: SavedVersionCall,
    signal: AbortSignal,
    ownsView: () => boolean,
    deadline = performance.now() + PROJECT_REPLY_MS,
  ): Promise<ReadResult> {
    const retired = () => signal.aborted || !ownsView();
    const unavailable = () => {
      if (retired()) return RETIRED;
      return performance.now() >= deadline ? TIMED_OUT : undefined;
    };
    const refusal = unavailable();
    if (refusal) return refusal;
    return new Promise<ReadResult>((resolve) => {
      const intent: ReadIntent = {
        call,
        unavailable,
        finish: (reply) => {
          clearTimeout(timer);
          signal.removeEventListener("abort", cancel);
          if (this.#active === intent) this.#active = null;
          if (this.#pending === intent) this.#pending = null;
          resolve(reply);
        },
      };
      const cancel = () => intent.finish(RETIRED);
      const timer = setTimeout(
        () => intent.finish(retired() ? RETIRED : TIMED_OUT),
        Math.ceil(deadline - performance.now()),
      );
      signal.addEventListener("abort", cancel, { once: true });
      this.#active?.finish(RETIRED);
      this.#pending?.finish(RETIRED);
      this.#pending = intent;
      this.#dispatch();
    });
  }

  #dispatch(): void {
    const intent = this.#pending;
    if (this.#busy || !intent) return;
    this.#pending = null;
    const refusal = intent.unavailable();
    if (refusal) {
      intent.finish(refusal);
      return;
    }
    this.#active = intent;
    this.#busy = true;
    void this.#run(intent.call);
  }

  async #run(call: SavedVersionCall): Promise<void> {
    let reply: ReadResult;
    try {
      const received = await this.#project.project?.(call);
      reply =
        this.#active && !this.#active.unavailable()
          ? (checkedSavedVersionReply(call, received) ?? {
              kind: "error",
              message: "Saved history sent an invalid reply.",
            })
          : RETIRED;
    } catch (error) {
      reply = readError(error);
    }
    const active = this.#active;
    active?.finish(active.unavailable() ?? reply);
    // A retired presentation does not release the slot. Only transport settlement reaches here.
    this.#busy = false;
    this.#dispatch();
  }
}

const readsByPort = new WeakMap<ProjectPort, SavedVersionReads>();

export function savedVersionReads(port: ProjectPort): SavedVersionReads {
  const existing = readsByPort.get(port);
  if (existing) return existing;
  const reads = new SavedVersionReads(port);
  readsByPort.set(port, reads);
  return reads;
}
