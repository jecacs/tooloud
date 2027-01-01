import type {
  BarView,
  Bend,
  Cell,
  DynamicLevel,
  DynamicMark,
  Exact,
  FrettedArticulation,
  FrettedVibrato,
  MeasureHead,
  Name,
  NoteBase,
  NoteView,
  Pitch,
  RepeatSection,
  ScoreWindow,
  SingleNoteArticulation,
  StaffView,
  Stop,
  TransitionCandidate,
  TransitionKind,
  View,
  WrittenValue,
} from "@too-loud/notation-adapter";
import {
  harmonicTarget,
  isBend,
  isSingleNoteArticulation,
  isStandardBass,
  isTransitionKind,
  validPickingDuration,
  validScoreBends,
  validScoreFrettedTechniques,
} from "@too-loud/notation-adapter";
import { type PlaybackState, Player } from "../playback/player.ts";
import {
  DEFAULT_PREVIEW_SPEED,
  isPreviewSpeed,
  MAX_BAR_RANGE,
  type PreviewClick,
  type PreviewSpeed,
} from "../playback/practice.ts";
import type { TrackMix } from "../playback/track-mix.ts";
import { startScore } from "../session/import.ts";
import type { Overview, OverviewChannel, OverviewMeasure } from "../session/overview.ts";
import { CallError } from "../session/port.ts";
import {
  type Action,
  type BarCommand,
  type BarContextEdit,
  type BarInsertion,
  type BarPoint,
  type BeatClipboard,
  type CaretRequest,
  type CaretStop,
  type Edit,
  EMPTY_SONG_METADATA,
  type ImportAccepted,
  type ImportSelection,
  type ImportUpload,
  type Intent,
  type Page,
  type PageRequest,
  type Passage,
  type Place,
  PROJECT_REPLY_MS,
  type ProjectCall,
  type ProjectResult,
  type RepeatSectionEdit,
  type Reply,
  type RetuneChoice,
  type RetuneDecision,
  type RetunePolicy,
  type ScoreChoice,
  type SessionPort,
  type SongMetadata,
  type StructureAction,
  type Submitted,
} from "../session/protocol.ts";

export { isPassageTechnique } from "../session/protocol.ts";

import { savedVersionReads } from "../session/saved-version-reads.ts";
import type { ScoreExportFormat } from "../session/score-export.ts";

import {
  agreesWithBarBeat,
  type BarContextChoice,
  type BarContextDraft,
  type BarContextKind,
  barContextDirty,
  barContextEdit,
  barContextEligible,
  barContextLaddersAgree,
  barContextName,
  isBarContextEdit,
  matchesBarContextCaret,
  matchesBarContextProjection,
  meterEnd,
  sameBarClipboard,
  validBarContextFields,
} from "./bar-context.ts";
import {
  BEAT_COMMANDS_UNAVAILABLE,
  type BeatRange,
  beatIndex,
  beatRange,
  MAX_CLIPBOARD_EVENTS,
  selectedBeats,
  writtenBeat,
} from "./beat-selection.ts";
import { bendPeak, matchesBendProjection, ownBend, sameBend } from "./bend.ts";
import { type DynamicGesture, dynamicsInBar } from "./dynamics.ts";
import { PlaybackFollow } from "./follow.ts";
import {
  frettedPartSetup,
  guitarPartSetup,
  initialBassStaff,
  matchesStructure,
  partTopology,
  restoredEmptyVoice,
  samePartTopology,
  staffVoices,
  structureAction,
  structureLanding,
  supportedFrettedScore,
  validBassClaims,
  voiceForStaff,
} from "./guitar-structure.ts";
import { type ClipboardTransfer, passageClipboard } from "./passage-clipboard.ts";
import {
  type PassageCommand,
  type PassageTarget,
  type PasteTarget,
  passageTarget,
  samePassagePlacement,
} from "./passage-target.ts";
import {
  isRepeatEdit,
  matchesRepeatProjection,
  type RepeatDraft,
  type RepeatTool,
  repeatAt,
  repeatEdit,
  repeatWindowsAgree,
  validRepeatTransitions,
  validRepeatWindow,
} from "./repeats.ts";
import {
  PendingRestore,
  type RestoreAttemptState,
  restoreVersionCall,
  validProjectedPage,
  validProjectedTransaction,
} from "./restore-version.ts";
import { type RestoreSelection, SavedVersions } from "./saved-versions.ts";
import { type ScoreExportBasis, ScoreExportDraft, type ScoreExportOwner } from "./score-export.ts";
import { overviewAgreesWithPage, requestOverview, ScoreOverview, verifiedOverview } from "./score-overview.ts";
import { sectionLabelError } from "./section-label.ts";
import { type SectionDirection, writtenBarWindows } from "./section-navigation.ts";
import { type TrackPreview, TrackPreviews } from "./track-mix.ts";
import { comparableTransitionBars, validTransitionProjection } from "./transitions.ts";
import { eligibleTremoloBarAttack, TREMOLO_BAR_VIBRATO } from "./tremolo-bar.ts";
import {
  ELECTRIC_HIGHEST_FRET,
  editableElectricTuning,
  frettedNeckChanged,
  guitarSetup,
  MAX_RETUNE_CHOICES,
  pitchMidi,
  sameTuning,
  validPitch,
} from "./tuning.ts";

import { BASES, compare, EXACT_ONSET, type Fraction, fraction, writtenEnd, writtenLength } from "./written-time.ts";

export {
  BAR_CONTEXT_METERS,
  type BarContextChoice,
  type BarContextDraft,
  type BarContextKind,
  barContextEligible,
  barContextMeterChoices,
} from "./bar-context.ts";
export type { PassageCommand } from "./passage-target.ts";
export type { RepeatDraft, RepeatTool } from "./repeats.ts";
export { BASES } from "./written-time.ts";

/** How many bars the window shows of a long score. */
export const WINDOW = 16;

const TRIPLET = { actual: 3, normal: 2 } as const;

export const isTriplet = ({ tuplet }: WrittenValue): boolean =>
  tuplet?.actual === TRIPLET.actual && tuplet.normal === TRIPLET.normal;

/** Something that the musician has to decide. Whatever is typed meanwhile waits for it. */
type Question =
  /** The pitch needs another string. Nothing changes before one is chosen. */
  | {
      readonly kind: "choose";
      readonly message: string;
      readonly choices: readonly Stop[];
      readonly picked: number;
      readonly pitch: Pitch;
    }
  /** The score had changed before the action arrived, or no answer came at all. */
  | { readonly kind: "stale" | "lost"; readonly message: string };

/** What the window says beside the music. */
export type Problem = Question | { readonly kind: "refused"; readonly message: string };

interface BarRange {
  readonly kind: "bars";
  readonly anchor: BarPoint;
  readonly focus: BarPoint;
}

interface BarDecision {
  readonly command: "paste" | "delete" | "pasteBeats";
  readonly message: string;
}

type Authority = Pick<ScoreWindow, "session" | "revision">;
type TechniqueEdit = Extract<Edit, { do: "setLetRing" | "setPalmMute" | "setArticulation" }>;
type LocalTechniqueEdit = Extract<TechniqueEdit, { do: "setArticulation" }> & {
  readonly articulation: SingleNoteArticulation;
};
interface VibratoGesture {
  readonly do: "vibrato";
  readonly note: Name;
  readonly strength: FrettedVibrato;
  readonly vibrato: FrettedVibrato | "off";
}

interface TremoloBarVibratoGesture {
  readonly do: "tremoloBarVibrato";
  readonly event: Name;
  /** Selected tone whose linked ink admits the gesture. */
  readonly note: Name;
  readonly strength: FrettedVibrato;
  readonly vibrato: FrettedVibrato | "off";
}

type VibratoChoice = VibratoGesture | TremoloBarVibratoGesture;

export interface TieGesture {
  readonly do: "tie";
  readonly endpoint: "from" | "to";
  readonly basis: EditorState;
  readonly edit: Extract<Edit, { do: "setTie" }>;
}

export interface TransitionGesture {
  readonly do: "transition";
  readonly basis: EditorState;
  readonly kind: TransitionKind;
  readonly edit: Extract<Edit, { do: "setTransition" }>;
}

export type TechniqueKind = Exclude<TechniqueEdit["do"], "setArticulation"> | FrettedArticulation;

export const TECHNIQUES = {
  setLetRing: "Let ring",
  setPalmMute: "Palm mute",
  dead: "Dead note",
  staccato: "Staccato",
  accent: "Accent",
  heavyAccent: "Heavy accent",
  tenuto: "Tenuto",
  ghost: "Ghost note",
  naturalHarmonic: "Natural harmonic",
  artificialHarmonic: "Artificial harmonic",
  tremoloEighth: "Tremolo picking, eighths",
  tremoloSixteenth: "Tremolo picking, sixteenths",
  tremoloThirtySecond: "Tremolo picking, thirty-seconds",
} as const satisfies Record<TechniqueKind, string>;

export function isLocalFrettedTechnique(kind: TechniqueKind): kind is SingleNoteArticulation {
  return isSingleNoteArticulation(kind);
}

function isLocalTechniqueEdit(gesture: Gesture): gesture is LocalTechniqueEdit {
  return gesture.do === "setArticulation" && isLocalFrettedTechnique(gesture.articulation);
}

export const VIBRATO = {
  slight: "Slight vibrato",
  wide: "Wide vibrato",
} as const satisfies Record<FrettedVibrato, string>;

function isTechniqueEdit(edit: Gesture | Edit): edit is TechniqueEdit {
  return edit.do === "setLetRing" || edit.do === "setPalmMute" || edit.do === "setArticulation";
}

function isVibratoChoice(gesture: Gesture): gesture is VibratoChoice {
  return gesture.do === "vibrato" || gesture.do === "tremoloBarVibrato";
}

export function isTechnique(gesture: Gesture): gesture is TechniqueEdit | VibratoChoice {
  return isVibratoChoice(gesture) || isTechniqueEdit(gesture);
}

function techniqueKind(edit: TechniqueEdit): TechniqueKind {
  return edit.do === "setArticulation" ? edit.articulation : edit.do;
}

export interface SongInformationDraft extends Authority {
  readonly values: SongMetadata;
}

type DraftEditStatus =
  { readonly kind: "applied" } | { readonly kind: "blocked" | "conflict" | "uncertain"; readonly message: string };
type DraftRefusal = { readonly kind: "refused"; readonly message: string };
export type TextEditResult = DraftEditStatus | DraftRefusal;

interface SectionOrigin extends Pick<EditorState, "view" | "string" | "place" | "selected"> {
  readonly page: Page;
  readonly stop: CaretStop;
}

export interface SectionDraft extends Authority {
  readonly at: BarPoint;
  readonly label: string;
  readonly origin: SectionOrigin;
}

export interface StructureDraft extends Authority {
  readonly action: StructureAction;
}

export interface BendDraft extends Authority {
  readonly note: Name;
  readonly part: Name;
  readonly written: Pitch;
  readonly stop: Stop;
  readonly midi: number;
  readonly bend: Bend | undefined;
}

export interface TuningDraft extends Authority {
  readonly mode: "capo" | "tuning";
  readonly capo: number;
  readonly part: Name;
  readonly tuning: readonly Pitch[];
  readonly highestFret: number;
}

export type TuningEditResult =
  DraftEditStatus | (DraftRefusal & { readonly retuneChoices?: readonly RetuneDecision[] });

type DialogDraft =
  SongInformationDraft | SectionDraft | TuningDraft | StructureDraft | BendDraft | BarContextDraft | RepeatDraft;
type DialogEdit =
  | Extract<Edit, { do: "setSongMetadata" | "setSection" | "retuneElectric" | "setCapo" | "setBend" }>
  | BarContextEdit
  | RepeatSectionEdit;
type SetupEdit = Extract<DialogEdit, { do: "retuneElectric" | "setCapo" }>;
type DialogAction = StructureAction | { do: "edit"; edits: readonly [DialogEdit] };
export type SongInformationResult = TextEditResult;

interface DialogSubmission {
  readonly intent: Intent & { action: DialogAction };
  readonly origin: EditorState | undefined;
  readonly request: PageRequest;
  readonly sectionOrigin?: SectionOrigin;
  answer: Submitted | CallError | null;
  checkedBarReceipt: Extract<Reply, { result: "done" }> | null;
  observedBassAddition?: Page;
  latestBassReadRevision?: string;
  pending: number;
  scopeRejected: boolean;
  onlyProtocolRefusals: boolean;
}

interface DialogDraftState {
  basis: DialogDraft;
  readonly origin: EditorState | undefined;
  readonly originCurrent: (() => boolean) | undefined;
  submission: DialogSubmission | null;
  busy: boolean;
  fingering: { readonly edit: SetupEdit; readonly decisions: readonly RetuneDecision[] } | null;
}

const SONG_INFORMATION_CONFLICT =
  "The score changed. Copy any draft text you want to keep, then reload the current song information.";
const SECTION_CONFLICT =
  "The score changed. Copy any draft text you want to keep, then close and reopen the marker on the intended bar.";
const STRUCTURE_CONFLICT = "The score or track changed. Reopen the command on the intended track.";
const DIALOG_EDIT_UNCERTAIN = "The edit result is unknown. Check the same edit before continuing.";
const dialogProtocolRefusal = (subject: string): DraftRefusal => ({
  kind: "refused",
  message:
    subject === "the bend"
      ? "The session could not read the bend."
      : `The session could not read the edit for ${subject}.`,
});

const draftName = (basis: DialogDraft): string => {
  if ("tool" in basis) return "the repeat section";
  if ("bend" in basis) return "the bend";
  if ("kind" in basis) return barContextName(basis.kind);
  if ("action" in basis) return "the track or voice change";
  if ("tuning" in basis) return basis.mode;
  return "at" in basis ? "the section marker" : "song information";
};

const locksDialogPlacement = (basis: DialogDraft): boolean =>
  "kind" in basis || "tool" in basis || "bend" in basis || "action" in basis || "mode" in basis;

const draftConflict = (basis: DialogDraft): TextEditResult => ({
  kind: "conflict",
  message:
    "kind" in basis || "tool" in basis
      ? "The score or placement changed. Close and reopen the editor on the intended bar and staff."
      : "bend" in basis
        ? "The score or selected tone changed. Close and reopen Bend on the intended note."
        : "action" in basis
          ? STRUCTURE_CONFLICT
          : "tuning" in basis
            ? `The score or track changed. Close and reopen Edit ${basis.mode} on the intended track.`
            : "at" in basis
              ? SECTION_CONFLICT
              : SONG_INFORMATION_CONFLICT,
});

interface AdmittedWindow {
  readonly session: Name;
  readonly part: Name | null;
  readonly measures: readonly BarPoint[];
  readonly generation: symbol;
}

interface BarTarget extends Authority {
  readonly range: BarRange | null;
  readonly from: BarPoint;
  readonly to: BarPoint;
}

interface BarConfirmation {
  readonly decision: BarDecision & { command: "paste" | "delete" };
  readonly target: BarTarget;
  readonly clipboard: string | null;
}

type BarAction = Extract<Action, { do: "bars" }>;

interface BarSubmission {
  readonly intent: Intent & { readonly action: BarAction };
  readonly request: PageRequest;
  readonly target: BarTarget;
  readonly transfer: BarTransfer | null;
  pending: number;
  reading: boolean;
  uncertain: boolean;
  acceptedRevision: string | null;
  /** Escape can dismiss this phase after the accepted revision is visible. */
  placement: AbortController | null;
  storageError: CallError | null;
}

type BarTransfer = ClipboardTransfer & { token: string | null };
type BarAnswer = Submitted | "malformed";
type BarRecovery = BarAnswer | CallError | null;

interface PassageConfirmation {
  readonly decision: BarDecision;
  readonly target: PasteTarget;
}

interface PassageSubmission {
  readonly target: PassageTarget;
  readonly intent: Intent & { action: { do: "beats"; passage: Passage } };
  readonly request: PageRequest;
  readonly transfer: ClipboardTransfer | null;
  pending: number;
  attempts: number;
  waiting: boolean;
  answer: Submitted | CallError | null;
}

interface SubmissionAuthority {
  unavailable: boolean;
  terminal: CallError | null;
  retireDecision?: () => void;
}

function observeSubmissionAuthority(authority: SubmissionAuthority, error: unknown): void {
  if (!(error instanceof CallError)) return;
  if (error.reason === "sessionUnavailable") authority.unavailable = true;
  // A confirmed closure supersedes provisional custody evidence for this invocation.
  if (authority.terminal?.reason === "closedSession") return;
  if (error.reason === "closedSession" || (error.reason === "projectUncertain" && !authority.terminal)) {
    authority.terminal = error;
  }
}

interface TechniqueSubmission {
  readonly before: EditorState;
  readonly edit: LocalTechniqueEdit;
  readonly intent: Intent;
  readonly request: PageRequest;
  readonly ownsPlace: () => boolean;
  observedRevision: string;
  pending: number;
  uncertain: boolean;
  readonly authority: SubmissionAuthority;
  tentativeRefusal: string | null;
}

const TECHNIQUE_WAIT = "Wait for the current technique edit to finish.";
const TECHNIQUE_UNKNOWN =
  "The technique edit result is unknown. Press Enter to check and retry, or Escape to check without submitting.";

type DocumentBlock = { readonly kind: "passage" | "restore" | "other"; readonly message: string };

export interface EditorState {
  /** Which score is open. */
  readonly score: ScoreChoice | "imported" | "project";
  readonly page: Page;
  /** The index of the caret in `page.stops`. */
  readonly caret: number;
  readonly view: View;
  /** The string of the caret. The staff uses it for new notes too. */
  readonly string: number;
  /** The place of the caret on the staff: 0 is the bottom line. */
  readonly place: number;
  readonly selected: Name | null;
  /** The input duration. */
  readonly step: WrittenValue;
  /** Digits of a fret that is not entered yet. */
  readonly typed: string;
  readonly problem: Problem | null;
  /** How many typed keys wait for the open question. */
  readonly waiting: number;
  /** Endpoints from the current revision, possibly in different windows. */
  readonly range?: BarRange | BeatRange | null;
  readonly barNotice?: string | null;
  readonly barDecision?: BarDecision | null;
  /** After a stale technique loses its tone, earlier ink cannot admit note input. */
  readonly noteInputRevision?: string;
}

/** Where a click landed, in names of the drawing that was clicked. */
export interface Click {
  /** The score that was on the screen. */
  readonly score: ScoreWindow;
  readonly view: View;
  readonly staff: Name;
  readonly measure: Name;
  /** The place under the pointer, or the start of its cell on another staff. */
  readonly onset: Exact;
  /**
   * For empty time on another staff, whose places the page does not list: the
   * cell, and how far the pointer is inside of it, from 0 to 1.
   */
  readonly inside: { readonly cell: number; readonly within: number } | null;
  /** The line or place beside the notes. */
  readonly string: number | null;
  readonly place: number | null;
  /** The note whose head or fret number was hit. */
  readonly note: Name | null;
}

/** One gesture of the musician. */
export type Gesture =
  | { readonly do: "digit"; readonly digit: number }
  | TechniqueEdit
  | VibratoGesture
  | TremoloBarVibratoGesture
  | DynamicGesture
  | TieGesture
  | TransitionGesture
  | { readonly do: "bars"; readonly command: BarCommand }
  | { readonly do: "extendBars"; readonly by: -1 | 1 }
  | { readonly do: "extendBeats"; readonly by: -1 | 1 }
  | { readonly do: "extendBarsTo"; readonly to: "first" | "last" }
  | { readonly do: "selectAllBars" }
  | { readonly do: "confirm" | "addTone" | "cancel" | "eraseDigit" | "delete" | "rest" | "triplet" | "undo" | "redo" }
  | { readonly do: "time" | "bar" | "line" | "string" | "semitone" | "length"; readonly by: -1 | 1 }
  | { readonly do: "edge"; readonly to: "first" | "last" }
  | { readonly do: "goto"; readonly bar: number }
  | { readonly do: "view"; readonly view: View }
  | { readonly do: "letter"; readonly letter: Pitch["step"] }
  | { readonly do: "base"; readonly base: NoteBase }
  | { readonly do: "dot"; readonly dots?: 1 | 2 }
  | { readonly do: "choose"; readonly index: number }
  | { readonly do: "click"; readonly click: Click };

export const SHEET_WRITES: ReadonlySet<Gesture["do"]> = new Set([
  "digit",
  "confirm",
  "addTone",
  "setLetRing",
  "setPalmMute",
  "setArticulation",
  "vibrato",
  "tremoloBarVibrato",
  "dynamic",
  "tie",
  "transition",
  "eraseDigit",
  "delete",
  "rest",
  "dot",
  "triplet",
  "string",
  "semitone",
  "length",
  "letter",
  "base",
]);

const BEAT_BOUNDARY = "Beat selection stops at unwritten time or the end of the score.";
const BEAT_PENDING = "Wait for the beat selection to finish.";
const STALE_BEATS = "The beat selection could not be verified on the current score.";
const NONLINEAR_BARS = "Whole-bar editing requires a score in written performance order without repeats.";
const STALE_BARS = "The score or bar selection changed. Select the bars again.";
const CHECK_BARS = "The bar action could not be verified. Review the current score before continuing.";
const RETRY_BARS = "The bar result is still unknown. Press Enter to retry the same action.";
const LOCATE_INSERTED_BARS =
  "Bars inserted. Press Enter to locate the first new bar or Escape to keep the current caret.";
const BAR_ATTEMPTS = 3;
const RETRY_PASSAGE = "The beat action result is unknown. Press Enter to check the same action.";
const PASSAGE_WAITING = "The beat action result is unknown. Waiting for the current request.";
const PASSAGE_SATURATED = "Previous beat action requests are still pending. No further request was issued.";
const CLIPBOARD_PENDING = "Wait for the current Copy or Cut to finish.";
const CLIPBOARD_CHANGED = "Copied beats changed. Select the destination and try Paste again.";
const PASSAGE_CALL_REFUSALS = new Set([
  "badCall",
  "badOnset",
  "badOperation",
  "badRevision",
  "badValue",
  "noScore",
  "unknownName",
  "unknownVoice",
  "projectBusy",
  "projectStorageFailed",
  "projectUnsupported",
  "projectUnavailable",
]);
/** Typed submit failures from before storage publication. Other replies need recovery. */
function definiteSubmitFailure(error: CallError): boolean {
  return PASSAGE_CALL_REFUSALS.has(error.reason);
}

// Keep one slot for an explicit retry after the automatic attempts time out.
const MAX_PENDING_BAR_ATTEMPTS = BAR_ATTEMPTS + 1;
function passageWait(submission: PassageSubmission): string {
  if (submission.waiting) return PASSAGE_WAITING;
  return submission.pending >= MAX_PENDING_BAR_ATTEMPTS ? PASSAGE_SATURATED : RETRY_PASSAGE;
}
const QUARTER: WrittenValue = { base: "quarter", dots: 0, tuplet: null };
const IMPORT_REPLY_MS = 2000;
const SAVE_AUTHORITY_LOST =
  "The Save result remains unknown because the previous score session could not be verified. " +
  "Reopen the project library in a new window to check the project. Restart the development server if needed.";
const RESTORE_WAIT = "Wait for the current Restore result.";
const RESTORE_UNKNOWN = "The Restore result is unknown. Use Check Restore result to check the same request.";
const RESTORE_RECOVERY =
  "If the result remains unavailable, restart Too Loud and open the project to check for recovery. Recovery is not guaranteed.";
const RESTORE_UNAVAILABLE =
  "The score session is no longer available. Restart Too Loud and open the project to check for recovery. Recovery is not guaranteed.";
const LAST_IMPORT_GENERATION = (1n << 64n) - 1n;
const STOPPED: PlaybackState = { phase: "idle", bar: null, progress: 0, message: null };
type PreviewPlayer = Pick<Player, "play" | "dispose"> &
  Partial<Pick<Player, "setLevel">> & { setTrackMix?(mix: TrackMix): void };
type MakePlayer = (
  prepare: NonNullable<SessionPort["preview"]>,
  changed: (state: PlaybackState) => void,
) => PreviewPlayer;

interface PreviewLevel {
  readonly volume: number;
  readonly muted: boolean;
}

interface Transport extends PlaybackState {
  readonly speed: PreviewSpeed;
  readonly loop: boolean;
  readonly loopTarget?: BarTarget;
  readonly countIn: boolean;
  readonly metronome: boolean;
}

type RecoveryOffer = Extract<ProjectResult, { kind: "recovery" }>;
type SaveCall = Extract<ProjectCall, { action: "save" }>;
type OpenProjectCall = Extract<ProjectCall, { action: "open" }>;
type RecoveryCall = Extract<ProjectCall, { token: string }>;
type CloseDocumentCall = Extract<ProjectCall, { action: "closeProject" | "leaveUncertain" }>;

export interface DocumentLifecycle {
  activationOf(source: Editor): number | undefined;
  opened(source: Editor, score: "project" | "imported", page: Page, displayName?: string): void;
  existing(source: Editor, id: string, session: Name): Promise<void>;
}

interface RestoreHeadWarning {
  readonly session: Name;
  readonly id: string;
  readonly head: string;
  readonly message: string;
}

interface ProjectFlow {
  readonly status: "ready" | "retrySave" | "retryRestore" | "restoreUnavailable" | "uncertain";
  readonly restore?: "checking" | "retry" | "waiting" | null;
  readonly restoreHeadWarning?: RestoreHeadWarning | null;
  readonly busy: boolean;
  readonly recoveryRetry?: boolean;
  readonly openRetryId?: string | null;
  readonly listing: boolean;
  readonly error: string | null;
  readonly notice: { readonly text: string; readonly quiet?: boolean; readonly restore?: true } | null;
  readonly ids: readonly string[] | null;
  readonly prompt: { readonly kind: "close" } | { readonly kind: "recovery"; readonly offer: RecoveryOffer } | null;
}

interface EditorRestore {
  readonly submission: PendingRestore;
  readonly ownsTarget: () => boolean;
  readonly number: number;
}

const PROJECT_READY: ProjectFlow = {
  status: "ready",
  restore: null,
  restoreHeadWarning: null,
  busy: false,
  listing: false,
  error: null,
  notice: null,
  ids: null,
  prompt: null,
};

/** A decision may already have reached Rust. Only the same intent can reconcile it. */
export class ImportReplyLost extends Error {
  constructor() {
    super("The import result is still unknown. Check the result to continue.");
  }
}

/**
 * The editor behind the window: a caret, a selection and a queue of gestures.
 *
 * It holds no music of its own. Every gesture runs after the ones before it
 * were answered, on the page that Rust sent last, so fast typing never acts on
 * an old score and nothing typed is lost while an answer is under way.
 *
 * A question to the musician stops the queue. Only a key pressed after the
 * question appeared can answer it.
 */
export class Editor {
  readonly #port: SessionPort;
  readonly #clipboard: ReturnType<typeof passageClipboard>;
  readonly #clipboardOwner = Symbol();
  readonly #documents: DocumentLifecycle | undefined;
  #documentOpening: { readonly score: ScoreChoice; readonly operation: string } | null = null;
  #documentClose: CloseDocumentCall | null = null;
  #recoveryDecision: RecoveryCall | null = null;
  #projectOpen: OpenProjectCall | null = null;
  readonly #listeners = new Set<() => void>();
  readonly #queueAvailabilityListeners = new Set<() => void>();
  readonly #playbackListeners = new Set<() => void>();
  readonly #levelListeners = new Set<() => void>();
  readonly #makePlayer: MakePlayer;
  #transport: Transport = {
    ...STOPPED,
    loop: false,
    speed: DEFAULT_PREVIEW_SPEED,
    countIn: false,
    metronome: false,
  };
  #playback: { readonly id: number; player?: PreviewPlayer } | null = null;
  #nextPlay = 0;
  readonly #follow: PlaybackFollow;
  readonly #overview: ScoreOverview;
  readonly overview: OverviewChannel;
  #draftVisible: ((target: EditorState) => boolean) | null = null;
  #previewDraft = false;
  #level: PreviewLevel = { volume: 100, muted: false };
  readonly #trackPreviews = new TrackPreviews((mix) => this.#playback?.player?.setTrackMix?.(mix));
  #project: ProjectFlow = PROJECT_READY;
  #savedVersionEpoch = 0;
  #listing: Promise<void> | null = null;
  #saveRetry: SaveCall | null = null;
  #restore: EditorRestore | null = null;
  #sheetPointerHeld = false;
  #dialogDraft: DialogDraftState | null = null;
  readonly #scoreExport: ScoreExportDraft;
  /** A neck change invalidates earlier ink even when Undo restores the original pitches. */
  #neckRevision: string | null = null;
  #state: EditorState | null = null;
  /** Gestures can change internal state before their asynchronous placement is published. */
  #publishedState: EditorState | null = null;
  #presentation = Symbol();
  #inputOwner = Symbol();
  #vibratoSubmitting = false;
  #transitionSubmitting = false;
  #techniqueSubmission: TechniqueSubmission | null = null;
  #paintedOwners = new WeakMap<ScoreWindow, symbol>();
  #queue: Promise<void> = Promise.resolve();
  /** Ends the open question. Null leaves the matter as it is. */
  #answer: ((choice: number | null) => void) | null = null;
  /** Scores that wait to be opened. What was typed for the old one ends here. */
  #opening = 0;
  /** Counts the moves that were given up. Keys typed after such a move meant another place. */
  #lostMoves = 0;
  #lastRefusedCaretRead = 0;
  /** Keys typed behind a click need that click to find its target. A new click gives them a new target. */
  #pendingClick: { placed: boolean } | null = null;
  /** Gestures that have not run yet. */
  #queued = 0;
  /** Includes work already removed from the gesture queue but still awaiting its answer. */
  #pending = 0;
  #pendingCaretReads = 0;
  #sectionReading = false;
  #voiceReading = false;
  #beatRead: { cancelled: boolean } | null = null;
  #importGeneration = 0n;
  #importDecision: { readonly token: string; readonly operation: string } | null = null;
  #accepting = false;
  #lastGesture = 0;
  /** Keys already waiting when the edit's target disappeared need a fresh click or input. */
  #lostTargetThrough = 0;
  /** Only Undo gestures already waiting need proof of the edit they were meant to undo. */
  #waitingUndo: { through: number; operation: string | null } | null = null;

  #barConfirmation: BarConfirmation | null = null;
  /** A Paste dispatched during Copy or Cut needs that transfer's acknowledged token. */
  #pendingTransfer: BarTransfer | null = null;
  #barSubmission: BarSubmission | null = null;
  #barRecoveryQueued = false;
  #barOwnerRetired = false;
  #passageConfirmation: PassageConfirmation | null = null;
  #passageQueued = false;
  #passageSubmission: PassageSubmission | null = null;

  constructor(
    port: SessionPort,
    makePlayer: MakePlayer = (prepare, changed) => new Player(prepare, changed),
    documents?: DocumentLifecycle,
  ) {
    this.#port = port;
    this.#clipboard = passageClipboard(port);
    this.#documents = documents;
    this.#follow = new PlaybackFollow(port, WINDOW);
    this.#overview = new ScoreOverview(port, () => this.#state?.page.score ?? null);
    this.overview = this.#overview;
    this.#makePlayer = makePlayer;
    this.#scoreExport = new ScoreExportDraft(
      port,
      () => this.#scoreExportOwner(),
      () => this.#scoreExportInputBlock(),
      () => this.#notifyInputAvailability(),
      newOperation,
      (call) => withinProjectWait(async () => port.scoreExport?.(call), "No score export reply came."),
    );
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  state = (): EditorState | null => this.#publishedState;

  #subscribeInputAvailability = (listener: () => void): (() => void) => {
    const unsubscribe = this.subscribe(listener);
    this.#queueAvailabilityListeners.add(listener);
    return () => {
      unsubscribe();
      this.#queueAvailabilityListeners.delete(listener);
    };
  };

  subscribeTechniqueAvailability = this.#subscribeInputAvailability;

  subscribeDynamicAvailability = this.#subscribeInputAvailability;

  subscribeTieAvailability = this.#subscribeInputAvailability;
  subscribeTransitionAvailability = this.#subscribeInputAvailability;

  subscribeFollowAvailability = this.#subscribeInputAvailability;

  /** Observe both editor availability and transfers initiated by another tab. */
  subscribeBeatAvailability = (listener: () => void): (() => void) => {
    const stopInput = this.#subscribeInputAvailability(listener);
    const stopClipboard = this.#clipboard.subscribe(listener);
    return () => {
      stopInput();
      stopClipboard();
    };
  };

  beatCommandsBlocked = (): boolean => this.#beatBlock() !== null;

  #beatBlock(): string | null {
    if (this.#passageSubmission) return passageWait(this.#passageSubmission);
    if (this.#state?.range?.kind === "beats") return BEAT_COMMANDS_UNAVAILABLE;
    return this.#beatRead ? BEAT_PENDING : null;
  }

  /** Deactivate a presentation without dropping its acknowledged selection. */
  cancelBeatExtension(): void {
    if (this.#beatRead) this.#beatRead.cancelled = true;
  }

  #refuseBeatCommand(): boolean {
    const message = this.#beatBlock();
    if (!message) return false;
    if (this.#state?.barNotice !== message) this.#barNotice(message);
    return true;
  }

  followAvailable = (): boolean =>
    !!this.#state &&
    !this.#opening &&
    !this.#inputBlock("following playback") &&
    !this.#projectBlock() &&
    !this.#project.prompt &&
    !this.#state.barDecision &&
    (!this.#state.problem || this.#state.problem.kind === "refused");

  techniqueAvailable = (): boolean =>
    !!this.#state &&
    !this.#opening &&
    !this.#inputBlock("editing a technique") &&
    !this.#projectBlock() &&
    !this.#project.prompt &&
    techniqueTarget(this.#state) !== null;

  dynamicAvailable = (): boolean =>
    !!this.#state &&
    !this.#opening &&
    !this.beatCommandsBlocked() &&
    !this.#inputBlock("editing a dynamic") &&
    !this.#projectBlock() &&
    !this.#project.prompt;

  tieAvailable = (): boolean =>
    !!this.#state &&
    !this.#opening &&
    !this.#inputBlock("editing a tie") &&
    !this.#projectBlock() &&
    !this.#project.prompt &&
    (tieGesture(this.#state) !== null || incomingTieGesture(this.#state) !== null);

  transitionAvailable = (): boolean =>
    this.#state !== null &&
    !this.#opening &&
    !this.#inputBlock("editing a transition") &&
    !this.#projectBlock() &&
    !this.#project.prompt &&
    (!this.#documents || this.#documents.activationOf(this) !== undefined) &&
    transitionSelection(this.#state) !== null;

  subscribeTextEditAvailability = (listener: () => void): (() => void) => {
    const input = this.#subscribeInputAvailability(listener);
    const playback = this.subscribePlayback(listener);
    return () => {
      input();
      playback();
    };
  };

  subscribeSongInformationAvailability = this.subscribeTextEditAvailability;

  songInformationAvailable = (): boolean => !this.#dialogDraft && !this.#dialogEditBlock("song information");

  subscribeScoreExport = (listener: () => void): (() => void) => {
    const stopInput = this.subscribeTextEditAvailability(listener);
    const stopClipboard = this.#clipboard.subscribe(listener);
    return () => {
      stopInput();
      stopClipboard();
    };
  };

  scoreExport = () => this.#scoreExport.state();

  scoreExportBlock = (): string | null => this.#scoreExport.block();

  beginScoreExport(): ScoreExportBasis | null {
    return this.#scoreExport.begin();
  }

  reviewScoreExport(basis: ScoreExportBasis, format: ScoreExportFormat, stem: string): Promise<void> {
    return this.#scoreExport.review(basis, format, stem);
  }

  approveScoreExport(basis: ScoreExportBasis): Promise<void> {
    return this.#scoreExport.approve(basis);
  }

  cancelScoreExport(basis: ScoreExportBasis): Promise<void> {
    return this.#scoreExport.cancel(basis);
  }

  checkScoreExport(basis: ScoreExportBasis): Promise<void> {
    return this.#scoreExport.check(basis);
  }

  resolveScoreExport(basis: ScoreExportBasis): Promise<void> {
    return this.#scoreExport.resolve(basis);
  }

  finishScoreExport(basis: ScoreExportBasis): boolean {
    return this.#scoreExport.finish(basis);
  }

  leaveScoreExport(basis: ScoreExportBasis): boolean {
    return this.#scoreExport.leave(basis);
  }

  #scoreExportOwner(): ScoreExportOwner | null {
    const page = this.#state?.page;
    const activation = this.#documents?.activationOf(this);
    if (!page || (this.#documents && activation === undefined)) return null;
    const { score, project } = page;
    return {
      session: score.session,
      revision: score.revision,
      parts: score.parts.length,
      writtenBars: score.measureCount,
      repeats: score.nonlinearForm === "repeat",
      voices: score.parts.map(({ staves }) =>
        staves.flatMap(({ bars }) => bars[0]?.voices.map(({ voice }) => voice) ?? []),
      ),
      activation: activation ?? null,
      project: project ? { ...project } : null,
    };
  }

  #scoreExportInputBlock(): string | null {
    if (!this.#state || this.#opening) return "Wait for the score to open.";
    if (this.#documents && this.#documents.activationOf(this) === undefined) return "Activate this score first.";
    if (this.#transport.phase === "starting" || this.#transport.phase === "playing")
      return "Stop MIDI preview before exporting the score.";
    if (
      this.#project.prompt ||
      this.#state?.barDecision ||
      this.#sectionReading ||
      this.#voiceReading ||
      this.#beatRead ||
      this.#documentClose ||
      this.#recoveryDecision ||
      this.#accepting ||
      this.#clipboard.pending ||
      this.#pendingTransfer ||
      this.#passageQueued
    )
      return "Finish the current editor action before exporting the score.";
    return this.#projectBlock("scoreExport") ?? this.#inputBlock("exporting the score");
  }

  barDurationAvailable = (): boolean =>
    !this.#sectionReading && !this.#dialogDraft && !this.#dialogEditBlock("bar duration");

  sectionAvailable = (): boolean =>
    !this.#dialogDraft &&
    !this.#dialogEditBlock("the section marker") &&
    !!this.#state &&
    !this.#state.range &&
    !!sectionHead(this.#state.page.score, currentStop(this.#state));

  bendAvailable = (): boolean =>
    !this.#dialogDraft &&
    !this.#guitarInputBlock("the bend") &&
    (!this.#documents || this.#documents.activationOf(this) !== undefined) &&
    this.#state !== null &&
    bendTarget(this.#state) !== null;

  barContextAvailable = (): boolean =>
    !this.#dialogDraft &&
    !this.#guitarInputBlock("the bar context") &&
    (!this.#documents || this.#documents.activationOf(this) !== undefined) &&
    this.#state !== null &&
    barContextTarget(this.#state) !== null;

  repeatAvailable = (): boolean =>
    !this.#dialogDraft &&
    !this.#repeatInputBlock() &&
    (!this.#documents || this.#documents.activationOf(this) !== undefined) &&
    this.#state !== null &&
    repeatTarget(this.#state) !== null;

  tuningAvailable = (): boolean =>
    !this.#dialogDraft && !this.#dialogEditBlock("tuning") && !!this.#state && !!electricTuningTarget(this.#state);

  bassAuditionAvailable = (): boolean =>
    !this.#dialogDraft &&
    !this.#dialogEditBlock("tuning") &&
    (!this.#documents || this.#documents.activationOf(this) !== undefined) &&
    !!this.#state &&
    isStandardBass(activePart(this.#state.page)?.instrument) &&
    voiceNumbers(this.#state).includes(this.#state.page.voice);

  capoAvailable = (): boolean =>
    !this.#dialogDraft && !this.#guitarInputBlock("capo") && !!this.#state && capoTarget(this.#state) !== null;

  structureAvailable = (): boolean =>
    !this.#dialogDraft &&
    !this.#guitarInputBlock("the track or voice change") &&
    (!this.#documents || this.#documents.activationOf(this) !== undefined) &&
    !!this.#state &&
    guitarStructureSupported(this.#state);

  voiceAvailable = (): boolean =>
    !this.#dialogDraft &&
    !this.#guitarInputBlock("the active voice") &&
    !!this.#state &&
    frettedPartSetup(activePart(this.#state.page)) !== null &&
    voiceNumbers(this.#state).includes(this.#state.page.voice);

  tuningDraftAvailable(basis: TuningDraft): boolean {
    const draft = this.#dialogDraft;
    const state = this.#state;
    return (
      draft?.basis === basis &&
      !draft.busy &&
      !draft.submission &&
      !!state &&
      sameAuthority(state.page.score, basis) &&
      matchesTuningDraft(state, basis) &&
      !(basis.mode === "capo" ? this.#guitarInputBlock("capo") : this.#dialogEditBlock("tuning"))
    );
  }

  #dialogEditBlock(subject: string, ownWork = false): string | null {
    if (!this.#state || this.#opening) return "Wait for the score to open.";
    if (this.#transport.phase === "starting" || this.#transport.phase === "playing")
      return `Stop MIDI preview before editing ${subject}.`;
    if (this.#project.prompt || this.#state.barDecision)
      return `Finish the open editor decision before editing ${subject}.`;
    return this.#projectBlock("dialogDraft") ?? this.#inputBlock(`editing ${subject}`, false, ownWork ? 1 : 0);
  }

  #guitarInputBlock(subject: string, ownWork = false): string | null {
    if (
      this.#sectionReading ||
      this.#beatRead ||
      (!ownWork && this.#voiceReading) ||
      this.#documentClose ||
      this.#recoveryDecision ||
      this.#accepting
    )
      return "Finish the current editor action first.";
    if (this.#state?.range || this.#follow.snapshot()?.page) return "Return to the editing caret first.";
    return this.#dialogEditBlock(subject, ownWork);
  }

  #repeatInputBlock(ownWork = false): string | null {
    if (this.#clipboard.pending || this.#pendingTransfer || this.#passageQueued || this.#passageSubmission)
      return "Finish the current clipboard or passage action first.";
    if (this.#barOwnerRetired || this.#barSubmission) return "Finish the current bar action first.";
    return this.#guitarInputBlock("the repeat section", ownWork);
  }

  #songInformationBasis(): SongInformationDraft {
    const { score, songMetadata } = this.#now().page;
    return { session: score.session, revision: score.revision, values: songMetadata ?? EMPTY_SONG_METADATA };
  }

  #beginDialogDraft<T extends DialogDraft>(basis: T, origin?: EditorState, originCurrent?: () => boolean): T {
    this.#dialogDraft = { basis, origin, originCurrent, submission: null, busy: false, fingering: null };
    this.#clearReadyProjectFeedback();
    this.#notifyInputAvailability();
    return basis;
  }

  beginSongInformation(): SongInformationDraft | null {
    return this.songInformationAvailable() ? this.#beginDialogDraft(this.#songInformationBasis()) : null;
  }

  beginSection(source: EditorState, printed?: BarPoint): SectionDraft | null {
    if (source !== this.#state || !this.sectionAvailable()) return null;
    const stop = currentStop(source);
    const { score } = source.page;
    const head = sectionHead(score, printed === undefined ? stop : printed);
    if (!head) return null;
    const { measure, number, section = "" } = head;
    if (typeof section !== "string" || (printed !== undefined && !section) || (section && sectionLabelError(section)))
      return null;
    const { page, view, string, place, selected } = source;
    return this.#beginDialogDraft(
      Object.freeze({
        session: score.session,
        revision: score.revision,
        at: Object.freeze({ measure, number }),
        label: section,
        origin: Object.freeze({ page, stop: Object.freeze({ ...stop }), view, string, place, selected }),
      }),
    );
  }

  beginStructure(source: EditorState, action: StructureAction): StructureDraft | null {
    if (source !== this.#state || !this.structureAvailable()) return null;
    const frozen = structureAction(source.page, action);
    if (!frozen) return null;
    const { session, revision } = source.page.score;
    const owner = this.#inputOwner;
    const activation = this.#documents?.activationOf(this);
    return this.#beginDialogDraft(
      Object.freeze({ session, revision, action: frozen }),
      source,
      () => owner === this.#inputOwner && activation === this.#documents?.activationOf(this),
    );
  }

  beginBend(source: EditorState, stillPlaced: (state: EditorState) => boolean): BendDraft | null {
    if (source !== this.#state || !this.bendAvailable() || !stillPlaced(source)) return null;
    const target = bendTarget(source);
    if (!target || source !== this.#state) return null;
    const { session, revision } = source.page.score;
    const { note, stop, written, midi, bend } = target;
    const part = activePart(source.page);
    if (!part) return null;
    const owner = this.#inputOwner;
    const activation = this.#documents?.activationOf(this);
    return this.#beginDialogDraft(
      Object.freeze({
        session,
        revision,
        note,
        part: part.part,
        written: Object.freeze({ ...written }),
        stop: Object.freeze({ ...stop }),
        midi,
        bend: bend && ownBend(bend),
      }),
      source,
      () => owner === this.#inputOwner && activation === this.#documents?.activationOf(this),
    );
  }

  beginBarContext(
    source: EditorState,
    kind: BarContextKind,
    stillPlaced: (state: EditorState) => boolean,
  ): BarContextDraft | null {
    if (source !== this.#state || !this.barContextAvailable()) return null;
    const owner = this.#inputOwner;
    const activation = this.#documents?.activationOf(this);
    const originCurrent = () => owner === this.#inputOwner && activation === this.#documents?.activationOf(this);
    const target = barContextTarget(source, kind);
    if (!target || !stillPlaced(source) || source !== this.#state || !originCurrent() || !this.barContextAvailable())
      return null;
    const { session, revision } = source.page.score;
    const { bar, head } = target;
    return this.#beginDialogDraft(
      Object.freeze({
        session,
        revision,
        kind,
        staff: source.page.staff,
        number: head.number,
        bar: Object.freeze({ ...bar }),
        measure: Object.freeze({ ...head, meter: head.meter && Object.freeze({ ...head.meter }) }),
      }),
      source,
      originCurrent,
    );
  }

  applyBarContext(
    basis: BarContextDraft,
    choice: BarContextChoice,
    stillPlaced: (state: EditorState) => boolean,
  ): Promise<TextEditResult> {
    const draft = this.#dialogDraft;
    if (draft?.basis !== basis || draft.busy)
      return Promise.resolve({ kind: "refused", message: "Open the current bar or wait for Apply to finish." });
    if (draft.submission) return Promise.resolve({ kind: "uncertain", message: DIALOG_EDIT_UNCERTAIN });
    const edit = barContextEdit(basis, choice);
    if (typeof edit === "string") return Promise.resolve({ kind: "refused", message: edit });
    return this.#applyDialogDraft(basis, { do: "edit", edits: [edit] }, stillPlaced);
  }

  checkBarContext(basis: BarContextDraft): Promise<TextEditResult> {
    return this.#applyDialogDraft(basis, null);
  }

  finishBarContext(basis: BarContextDraft): boolean {
    return this.#finishDialogDraft(basis);
  }

  beginRepeat(source: EditorState, tool: RepeatTool, stillPlaced: (state: EditorState) => boolean): RepeatDraft | null {
    if (source !== this.#state || !this.repeatAvailable()) return null;
    const owner = this.#inputOwner;
    const activation = this.#documents?.activationOf(this);
    const originCurrent = () => owner === this.#inputOwner && activation === this.#documents?.activationOf(this);
    const target = repeatTarget(source);
    if (!target || !stillPlaced(source) || source !== this.#state || !originCurrent() || !this.repeatAvailable())
      return null;
    const {
      score: { session, revision, measureCount },
      staff,
      voice,
    } = source.page;
    const { measure, number } = target;
    const existing = repeatAt(source.page.score, number);
    return this.#beginDialogDraft(
      Object.freeze({
        session,
        revision,
        measureCount,
        staff,
        voice,
        measure,
        number,
        tool,
        existing: existing ? Object.freeze({ ...existing }) : null,
      }),
      source,
      originCurrent,
    );
  }

  applyRepeat(
    basis: RepeatDraft,
    choice: RepeatSection | "off",
    stillPlaced: (state: EditorState) => boolean,
  ): Promise<TextEditResult> {
    const draft = this.#dialogDraft;
    if (draft?.basis !== basis || draft.busy)
      return Promise.resolve({
        kind: "refused",
        message: "Open the current repeat section or wait for Apply to finish.",
      });
    if (draft.submission) return Promise.resolve({ kind: "uncertain", message: DIALOG_EDIT_UNCERTAIN });
    const edit = repeatEdit(basis, choice);
    if (typeof edit === "string") return Promise.resolve({ kind: "refused", message: edit });
    return this.#applyDialogDraft(basis, { do: "edit", edits: [edit] }, stillPlaced);
  }

  checkRepeat(basis: RepeatDraft): Promise<TextEditResult> {
    return this.#applyDialogDraft(basis, null);
  }

  finishRepeat(basis: RepeatDraft): boolean {
    return this.#finishDialogDraft(basis);
  }

  applyBend(
    basis: BendDraft,
    bend: Bend | "off",
    stillPlaced: (state: EditorState) => boolean,
  ): Promise<TextEditResult> {
    if (this.#dialogDraft?.basis === basis && this.#dialogDraft.submission)
      return Promise.resolve({ kind: "uncertain", message: DIALOG_EDIT_UNCERTAIN });
    if (bend !== "off" && (!isBend(bend) || basis.midi + bendPeak(bend) / 2 > 127))
      return Promise.resolve({ kind: "refused", message: "Choose a valid bend within this note’s pitch range." });
    if (sameBend(basis.bend, bend === "off" ? undefined : bend))
      return Promise.resolve({ kind: "refused", message: "The bend is unchanged." });
    const edit = Object.freeze({
      do: "setBend",
      note: basis.note,
      bend: bend === "off" ? bend : ownBend(bend),
    } as const);
    return this.#applyDialogDraft(basis, { do: "edit", edits: [edit] }, stillPlaced);
  }

  checkBend(basis: BendDraft): Promise<TextEditResult> {
    return this.#applyDialogDraft(basis, null);
  }

  finishBend(basis: BendDraft): boolean {
    return this.#finishDialogDraft(basis);
  }

  applyStructure(basis: StructureDraft, stillPlaced: (state: EditorState) => boolean): Promise<TextEditResult> {
    if (this.#dialogDraft?.basis === basis && this.#dialogDraft.submission)
      return Promise.resolve({ kind: "uncertain", message: DIALOG_EDIT_UNCERTAIN });
    return this.#applyDialogDraft(basis, basis.action, stillPlaced);
  }

  checkStructure(basis: StructureDraft): Promise<TextEditResult> {
    return this.#applyDialogDraft(basis, null);
  }

  finishStructure(basis: StructureDraft): boolean {
    return this.#finishDialogDraft(basis);
  }

  beginTuning(source: EditorState): TuningDraft | null {
    return source === this.#state && this.tuningAvailable()
      ? this.#beginSetup(source, "tuning", electricTuningTarget(source))
      : null;
  }

  beginCapo(source: EditorState): TuningDraft | null {
    return source === this.#state && this.capoAvailable() ? this.#beginSetup(source, "capo", capoTarget(source)) : null;
  }

  #beginSetup(
    source: EditorState,
    mode: TuningDraft["mode"],
    target: ReturnType<typeof capoTarget>,
  ): TuningDraft | null {
    if (!target) return null;
    const { session, revision } = source.page.score;
    const { part, instrument } = target;
    return this.#beginDialogDraft(
      Object.freeze({
        session,
        revision,
        mode,
        part,
        capo: instrument.capo,
        highestFret: instrument.highestFret,
        tuning: Object.freeze(instrument.strings.map(({ open }) => Object.freeze({ ...open }))),
      }),
      source,
    );
  }

  reloadSongInformation(basis: SongInformationDraft): SongInformationDraft | null {
    const draft = this.#dialogDraft;
    if (draft?.basis !== basis || draft.busy || draft.submission || this.#dialogEditBlock(draftName(basis)))
      return null;
    if (this.#now().page.score.session !== basis.session) return null;
    const next = this.#songInformationBasis();
    draft.basis = next;
    return next;
  }

  finishSongInformation(basis: SongInformationDraft): boolean {
    return this.#finishDialogDraft(basis);
  }

  finishSection(basis: SectionDraft): boolean {
    return this.#finishDialogDraft(basis);
  }

  finishTuning(basis: TuningDraft): boolean {
    return this.#finishDialogDraft(basis);
  }

  #finishDialogDraft(basis: DialogDraft): boolean {
    const draft = this.#dialogDraft;
    if (draft?.basis !== basis || draft.busy || draft.submission) return false;
    this.#dialogDraft = null;
    this.#notifyInputAvailability();
    return true;
  }

  applySongInformation(
    basis: SongInformationDraft,
    { title, artist, author }: SongMetadata,
  ): Promise<SongInformationResult> {
    return this.#applyDialogDraft(basis, { do: "edit", edits: [{ do: "setSongMetadata", title, artist, author }] });
  }

  applySection(basis: SectionDraft, label: string): Promise<TextEditResult> {
    const invalid = label === "" ? null : sectionLabelError(label);
    if (this.#dialogDraft?.basis === basis && this.#dialogDraft.submission)
      return Promise.resolve({ kind: "uncertain", message: DIALOG_EDIT_UNCERTAIN });
    if (invalid || label === basis.label)
      return Promise.resolve({ kind: "refused", message: invalid ?? "The section label is unchanged." });
    return this.#applyDialogDraft(basis, { do: "edit", edits: [{ do: "setSection", at: basis.at, label }] });
  }

  checkSection(basis: SectionDraft): Promise<TextEditResult> {
    return this.#applyDialogDraft(basis, null);
  }

  clearTuningChoices(basis: TuningDraft): void {
    const draft = this.#dialogDraft;
    if (draft?.basis === basis && !draft.busy && !draft.submission) draft.fingering = null;
  }

  applyTuning(
    basis: TuningDraft,
    tuning: readonly Pitch[],
    preserve: RetunePolicy,
    choices: readonly RetuneChoice[],
  ): Promise<TuningEditResult> {
    if (basis.mode !== "tuning")
      return Promise.resolve({ kind: "refused", message: "Open Edit tuning for the current track." });
    if (tuning.length !== basis.tuning.length || Array.from(tuning).some((pitch) => !validPitch(pitch, "open")))
      return this.#rejectSetup(basis, "Enter open pitches from C-1 through G6.");
    if ((basis.capo > 0 || basis.highestFret === ELECTRIC_HIGHEST_FRET) && sameTuning(tuning, basis.tuning))
      return this.#rejectSetup(basis, "The tuning is unchanged.");
    return this.#applySetup(basis, {
      do: "retuneElectric",
      part: basis.part,
      tuning: Object.freeze(tuning.map(({ step, alteration, octave }) => Object.freeze({ step, alteration, octave }))),
      preserve,
      choices,
    });
  }

  applyCapo(
    basis: TuningDraft,
    capo: number,
    preserve: RetunePolicy,
    choices: readonly RetuneChoice[],
  ): Promise<TuningEditResult> {
    if (basis.mode !== "capo")
      return Promise.resolve({ kind: "refused", message: "Open Edit capo for the current track." });
    if (!Number.isInteger(capo) || capo < 0 || capo > basis.highestFret)
      return this.#rejectSetup(basis, "Choose a capo fret from zero through the highest physical fret.");
    if (basis.tuning.some((pitch) => !validPitch(pitch, "open")))
      return this.#rejectSetup(basis, "The open pitches must be between C-1 and G6.");
    if (capo === basis.capo) return this.#rejectSetup(basis, "The capo is unchanged.");
    return this.#applySetup(basis, { do: "setCapo", part: basis.part, capo, preserve, choices });
  }

  #rejectSetup(basis: TuningDraft, message: string): Promise<TuningEditResult> {
    if (this.#dialogDraft?.basis === basis && this.#dialogDraft.submission)
      return Promise.resolve({ kind: "uncertain", message: DIALOG_EDIT_UNCERTAIN });
    this.clearTuningChoices(basis);
    return Promise.resolve({ kind: "refused", message });
  }

  #applySetup(basis: TuningDraft, proposed: SetupEdit): Promise<TuningEditResult> {
    const draft = this.#dialogDraft;
    if (draft?.basis !== basis)
      return Promise.resolve({ kind: "refused", message: `Open Edit ${basis.mode} for the current track.` });
    if (draft.submission) return Promise.resolve({ kind: "uncertain", message: DIALOG_EDIT_UNCERTAIN });
    const { preserve, choices } = proposed;
    if (draft.fingering && !sameSetupProposal(proposed, draft.fingering.edit)) this.clearTuningChoices(basis);
    if (
      (preserve !== "frets" && preserve !== "pitches") ||
      !Array.isArray(choices) ||
      choices.length > MAX_RETUNE_CHOICES ||
      choices.some(
        (choice: RetuneChoice) => !choice || typeof choice.note !== "string" || !Number.isInteger(choice.string),
      )
    )
      return Promise.resolve({ kind: "refused", message: "Invalid setup policy or fingering choices." });
    const frozenChoices = Object.freeze(
      choices.map(({ note, string }: RetuneChoice) => Object.freeze({ note, string })),
    );
    const edit = Object.freeze({ ...proposed, choices: frozenChoices });
    if (!matchesRetuneChoices(edit, draft.fingering))
      return Promise.resolve({ kind: "refused", message: "Choose an offered fingering for each note." });
    if (choices.length === 0) this.clearTuningChoices(basis);
    return this.#applyDialogDraft(basis, { do: "edit", edits: [edit] });
  }

  checkTuning(basis: TuningDraft): Promise<TuningEditResult> {
    return this.#applyDialogDraft(basis, null);
  }

  async #applyDialogDraft(
    basis: DialogDraft,
    action: DialogAction | null,
    stillPlaced?: (state: EditorState) => boolean,
  ): Promise<TuningEditResult> {
    const draft = this.#dialogDraft;
    const subject = draftName(basis);
    if (draft?.basis !== basis || draft.busy)
      return { kind: "refused", message: `Wait for the current edit for ${subject} to finish.` };
    const conflict = draftConflict(basis);
    const guitarCommand =
      "kind" in basis || "bend" in basis || "action" in basis || ("mode" in basis && basis.mode === "capo");
    const block = (ownWork = false) =>
      "tool" in basis
        ? this.#repeatInputBlock(ownWork)
        : guitarCommand
          ? this.#guitarInputBlock(subject, ownWork)
          : this.#dialogEditBlock(subject, ownWork);
    const ownsSession = (state: EditorState) => state.page.score.session === basis.session;
    if (!ownsSession(this.#now())) {
      draft.submission = null;
      return conflict;
    }
    if (!draft.submission && !sameAuthority(this.#now().page.score, basis)) return conflict;
    const blocked = block();
    if (blocked) return { kind: draft.submission ? "uncertain" : "refused", message: blocked };
    if (!action && !draft.submission) return { kind: "refused", message: "There is no edit to check." };

    draft.busy = true;
    let result: TuningEditResult = conflict;
    try {
      await this.#enqueue(async () => {
        if (this.#dialogDraft !== draft) return;
        const before = this.#now();
        if (!ownsSession(before)) {
          draft.submission = null;
          return;
        }
        const blocked = block(true);
        if (blocked) {
          result = { kind: draft.submission ? "uncertain" : "refused", message: blocked };
          return;
        }

        const firstAttempt = draft.submission === null;
        if (
          firstAttempt &&
          (!sameAuthority(before.page.score, basis) ||
            ("action" in basis &&
              (before !== draft.origin ||
                !draft.originCurrent?.() ||
                !stillPlaced?.(before) ||
                before !== this.#state ||
                !draft.originCurrent())) ||
            ("bend" in basis &&
              (!draft.origin ||
                before.page !== draft.origin.page ||
                !sameDraftPlacement(draft.origin, before) ||
                !matchesBendDraft(before, basis) ||
                !draft.originCurrent?.() ||
                !stillPlaced?.(before))) ||
            (("kind" in basis || "tool" in basis) &&
              (!draft.origin ||
                before.page !== draft.origin.page ||
                before.step !== draft.origin.step ||
                !sameDraftPlacement(draft.origin, before) ||
                !("kind" in basis ? barContextTarget(before, basis.kind) : repeatTarget(before)) ||
                !draft.originCurrent?.() ||
                !stillPlaced?.(before) ||
                before !== this.#state ||
                !draft.originCurrent() ||
                ("tool" in basis && !!block(true)))) ||
            ("at" in basis && !matchesSectionDraft(before, basis)) ||
            ("tuning" in basis &&
              (!matchesTuningDraft(before, basis) || !draft.origin || !sameDraftPlacement(draft.origin, before))))
        )
          return;

        const submission =
          draft.submission ??
          (action &&
            ({
              intent: Object.freeze({
                session: basis.session,
                expected: basis.revision,
                operation: newOperation(),
                action:
                  action.do === "edit" ? Object.freeze({ do: "edit", edits: Object.freeze(action.edits) }) : action,
              }),
              request: frozenRequest(this.#request(this.#caretRequest())),
              origin: draft.origin,
              ...("at" in basis ? { sectionOrigin: basis.origin } : {}),
              answer: null,
              checkedBarReceipt: null,
              pending: 0,
              scopeRejected: false,
              onlyProtocolRefusals: "kind" in basis || "tool" in basis || "bend" in basis,
            } satisfies DialogSubmission));
        if (!submission) return;
        draft.submission = submission;
        result = await this.#deliverDialogEdit(draft, submission, firstAttempt);
        if (result.kind !== "uncertain") draft.submission = null;
        const submitted = submission.intent.action;
        const edit = submitted.do === "edit" ? submitted.edits[0] : null;
        if (
          (edit?.do === "retuneElectric" || edit?.do === "setCapo") &&
          result.kind === "refused" &&
          result.retuneChoices
        )
          draft.fingering = { edit, decisions: result.retuneChoices };
      }, false);
    } finally {
      draft.busy = false;
      this.#notifyInputAvailability();
    }
    return result;
  }

  async #deliverDialogEdit(
    draft: DialogDraftState,
    submission: DialogSubmission,
    firstDelivery: boolean,
  ): Promise<TuningEditResult> {
    const attempts = firstDelivery ? 2 : 1;
    const { intent, request, origin } = submission;
    const { session, expected, operation } = intent;
    const repeat = "tool" in draft.basis;
    const checkedBar = "kind" in draft.basis || repeat;
    const bassAdd = intent.action.do === "addGuitar" && intent.action.preset === "bass4";
    const verifyLadders = "kind" in draft.basis && draft.basis.kind !== "meter" && !!origin && isFretted(origin);
    const subject = draftName(draft.basis);
    const conflict = draftConflict(draft.basis);
    const lostOwner = () =>
      this.#dialogDraft !== draft || draft.submission !== submission || this.#state?.page.score.session !== session;
    const install = (page: Page) => {
      if (lostOwner()) return false;
      const live = this.#now();
      if (page.score.revision === live.page.score.revision) return repeatWindowsAgree(live.page.score, page.score);
      if (!this.#show(page)) return false;
      // A late historical receipt keeps the selection belonging to the current editor.
      if (!submission.sectionOrigin || page.lastOperation !== operation) this.#select(live.selected);
      if (page.lastOperation === operation) this.#waitingUndo = null;
      return true;
    };

    const consumeAuthorityError = (error?: unknown) => {
      if (lostOwner()) return conflict;
      if (isDialogEditAuthorityError(error)) rememberDialogAnswer(submission, error, conflict);
      return this.#dialogEditAuthorityError(submission.answer);
    };
    const consumeAnswer = () => {
      if (lostOwner()) return conflict;
      const answer = submission.answer;
      if (answer instanceof CallError) return consumeAuthorityError();
      if (!answer)
        return !firstDelivery && submission.onlyProtocolRefusals && submission.pending === 0
          ? dialogProtocolRefusal(subject)
          : null;
      if (answer.reply.result !== "done" && (submission.pending > 0 || (repeat && submission.checkedBarReceipt)))
        return null;
      const result = dialogEditAnswer(submission, answer, conflict);
      if (!result) return null;
      if (bassAdd && (result.kind === "applied" || result.kind === "conflict")) return null;
      if (result.kind === "applied") {
        // A corroborating read can see an intervening operation or Save. Inverse edits
        // can also return to the opening or saved content and clear Close protection.
        if (repeat || verifyLadders || (checkedBar && barContextDirty(answer.page) === false)) return null;
        if (!install(answer.page)) return conflict;
      }
      if (result.kind === "conflict") install(answer.page);
      return result;
    };
    let repairedPage: Page | null = null;
    const consumeSupersededBarEdit = (page: Page | null) => {
      const accepted = submission.answer;
      if (!checkedBar || !page || accepted instanceof CallError) return null;
      const repaired = page === repairedPage && origin && !hasWrittenLane(page, origin.page);
      const reply = repaired || repeat ? submission.checkedBarReceipt : accepted?.reply;
      if (
        reply?.result !== "done" ||
        page.score?.revision === reply.revision ||
        !revisionAtLeast(page.score?.revision, accepted?.page.score.revision ?? reply.revision)
      )
        return null;
      // The exact receipt identifies the edit, while a separately checked
      // current page owns the surviving lane and any later transactions.
      const scope = repaired
        ? { ...submission, request: { ...request, staff: page.staff, voice: page.voice } }
        : submission;
      const result = dialogEditAnswer(scope, { reply, page }, conflict);
      return result?.kind === "conflict" && install(page) ? result : null;
    };
    const prior = consumeAnswer();
    if (prior) return prior;

    for (
      let attempt = 0;
      attempt < attempts &&
      submission.pending < 2 &&
      !submission.answer &&
      !submission.scopeRejected &&
      !submission.observedBassAddition;
      attempt += 1
    ) {
      try {
        await withinProjectWait(async () => {
          submission.pending += 1;
          try {
            const answer = await this.#port.submit(intent, request);
            submission.onlyProtocolRefusals = false;
            if (!lostOwner()) rememberDialogAnswer(submission, answer, conflict);
          } catch (error) {
            // A deadline leaves this delivery pending. Classify only its eventual result.
            if (!(error instanceof CallError) || error.reason !== "badCall") submission.onlyProtocolRefusals = false;
            if (!lostOwner()) {
              if (isDialogEditAuthorityError(error)) rememberDialogAnswer(submission, error, conflict);
              // A transport callback can arrive after its delivery deadline.
              if (origin && isMissingLane(error)) submission.scopeRejected = true;
            }
            throw error;
          } finally {
            submission.pending -= 1;
            if (!lostOwner()) this.#notifyInputAvailability();
          }
        }, `No answer came for ${subject}.`);
        const result = consumeAnswer();
        if (result) return result;
      } catch (error) {
        const blocked = consumeAuthorityError(error);
        if (blocked) return blocked;
        if (error instanceof CallError) {
          if (error.reason === "badCall" && !submission.answer && submission.pending === 0) {
            if (!origin)
              return {
                kind: "refused",
                message: `The session could not read the edit for ${subject}. Check the text.`,
              };
            // After a deadline, Check can establish that every attempt was definitively refused.
            if (submission.onlyProtocolRefusals && (!firstDelivery || attempt === 0))
              return dialogProtocolRefusal(subject);
          }
          break;
        }
      }
    }

    const current = () => !lostOwner() && this.#opening === 0 && !this.#barOwnerRetired;
    const scoped = !!origin && submission.scopeRejected;
    const readScope = async (source: EditorState, missingOriginalLane = false) => {
      const page = await this.#readRecoveryPlacement(
        source,
        request,
        current,
        (error, wanted) => {
          if (isDialogEditAuthorityError(error)) rememberDialogAnswer(submission, error, conflict);
          if (isMissingLane(error) && wanted.staff === request.staff && wanted.voice === request.voice)
            missingOriginalLane = true;
        },
        checkedBar || bassAdd
          ? (page) =>
              validProjectedPage(page) &&
              verifiedBarBeats(page) &&
              (!bassAdd || !page.project || typeof page.project.dirty === "boolean")
          : undefined,
      );
      // A checked fallback can prove a historical receipt only after the
      // authority has rejected the original named lane.
      if (checkedBar && missingOriginalLane && page && (page.staff !== request.staff || page.voice !== request.voice))
        repairedPage = page;
      return page;
    };
    if (bassAdd && origin && (submission.answer || !submission.scopeRejected)) {
      return this.#confirmBassAddition(submission, origin, current, () => readScope(origin), install, consumeAnswer);
    }
    let scopedPage: Page | null = null;
    try {
      const read = (at: PageRequest) => withinProjectWait(() => this.#port.read(session, at), "No score page came.");
      const readBarPlacement = (at: PageRequest) =>
        read(at).catch((error: unknown) => {
          if (checkedBar && origin && at === request && isMissingLane(error)) return readScope(origin, true);
          throw error;
        });
      const point = origin ? currentStop(origin) : currentStop(this.#now());
      const action = intent.action;
      let wanted = request;
      if (origin && action.do !== "edit" && action.do !== "addGuitar") {
        const landing = structureLanding(action, origin.page, origin.page);
        if (landing) wanted = { ...request, ...landing };
      }
      let page: Page | null;
      if (origin && scoped) {
        scopedPage = await readScope(origin);
        page = scopedPage;
      } else {
        page = await readBarPlacement(wanted).catch((error: unknown) => {
          if (!isMissingLane(error)) throw error;
          const caret = { number: point.number, onset: "first" } as const;
          return read(origin ? { ...request, staff: null, voice: 1, caret } : { ...request, caret });
        });
      }
      const result = consumeSupersededBarEdit(page) ?? consumeAnswer();
      if (result) return result;
      if (page && verifiedPage(page, session, expected) && page.score.revision !== expected) {
        if (
          origin &&
          action.do !== "edit" &&
          (scoped || action.do === "addGuitar") &&
          page.lastOperation === operation &&
          verifiedDialogProjection(submission, page)
        ) {
          const landing = structureLanding(action, origin.page, page);
          if (landing && (page.staff !== landing.staff || page.voice !== landing.voice)) {
            page = await read({ ...request, ...landing });
            const received = consumeAnswer();
            if (received) return received;
          }
        }
        const answer = submission.answer;
        const acknowledged =
          checkedBar &&
          answer &&
          !(answer instanceof CallError) &&
          answer.reply.result === "done" &&
          answer.reply.revision === page.score.revision &&
          answer.page.score.revision === page.score.revision
            ? answer.page
            : null;
        const needsMatchingReads =
          !acknowledged &&
          submission.checkedBarReceipt?.revision === page.score.revision &&
          !matchesDialogEdit(submission, page);
        // A page cannot prove that a later Save cleared the dirty flag.
        const checked = preserveBarContextDirty(page, needsMatchingReads || acknowledged?.project?.dirty === true);
        if (
          !bassAdd &&
          checked.lastOperation === operation &&
          (!repeat || !acknowledged || repeatWindowsAgree(acknowledged.score, checked.score)) &&
          matchesDialogEdit(submission, checked, acknowledged !== null || needsMatchingReads)
        ) {
          if (verifyLadders || needsMatchingReads) {
            // A receipt without an admissible page only identifies the edit.
            // Corroborate its projection and concurrent clipboard in two local reads.
            const proof =
              needsMatchingReads || !answer || answer instanceof CallError
                ? await readBarPlacement(wanted)
                : answer.page;
            const settled = consumeSupersededBarEdit(proof);
            if (settled) return settled;
            const proofPage = proof && preserveBarContextDirty(proof, needsMatchingReads);
            if (
              !proofPage ||
              proofPage.lastOperation !== operation ||
              !matchesDialogEdit(submission, proofPage, needsMatchingReads) ||
              !barContextLaddersAgree(checked, proofPage) ||
              (repeat && !repeatWindowsAgree(checked.score, proofPage.score)) ||
              (needsMatchingReads &&
                (!sameBarClipboard(checked.clipboard, proofPage.clipboard) ||
                  barContextDirty(checked) !== barContextDirty(proofPage)))
            ) {
              if (submission.answer === answer) submission.answer = null;
              return { kind: "uncertain", message: DIALOG_EDIT_UNCERTAIN };
            }
            const result = consumeAnswer();
            if (result) return result;
          }
          if (install(checked)) return { kind: "applied" };
        }
        if (!origin && (!submission.sectionOrigin || page.lastOperation !== operation)) {
          install(page);
          return conflict;
        }
      }
    } catch (error) {
      const blocked = consumeAuthorityError(error);
      if (blocked) return blocked;
    }

    if (origin && submission.scopeRejected) {
      // A late typed rejection may have arrived while the usual projection read was in flight.
      const page = scoped ? scopedPage : await readScope(origin);
      const result = consumeSupersededBarEdit(page) ?? consumeAnswer();
      if (result) return result;
      if (
        page &&
        current() &&
        (!checkedBar || (page.staff === request.staff && page.voice === request.voice)) &&
        !submission.answer &&
        submission.pending === 0 &&
        page.score.revision !== expected &&
        page.lastOperation !== operation &&
        request.staff !== null
      ) {
        // An intervening Undo can restore the lane that caused the original rejection.
        if (install(page)) return conflict;
      }
    }
    return consumeAnswer() ?? { kind: "uncertain", message: DIALOG_EDIT_UNCERTAIN };
  }

  /** A verified Add reply identifies the new staff. A live read decides whether it is still current. */
  async #confirmBassAddition(
    submission: DialogSubmission,
    origin: EditorState,
    current: () => boolean,
    readOrigin: () => Promise<Page | null>,
    install: (page: Page) => boolean,
    consumeAnswer: () => TuningEditResult | null,
  ): Promise<TuningEditResult> {
    const uncertain = { kind: "uncertain", message: DIALOG_EDIT_UNCERTAIN } as const;
    const { intent, request } = submission;
    const action = intent.action;
    if (action.do !== "addGuitar") return uncertain;

    const revision = String(BigInt(intent.expected) + 1n);
    const canUseRevision = (value: string) => {
      const latest = submission.answer;
      return (
        !(latest instanceof CallError) &&
        revisionAtLeast(value, submission.latestBassReadRevision ?? intent.expected) &&
        (!latest || revisionAtLeast(value, latest.page.score.revision))
      );
    };
    const recordRead = (page: Page) => {
      const value = page.score.revision;
      if (!current() || !canUseRevision(value)) return false;
      if (
        value !== intent.expected &&
        (typeof page.lastOperation !== "string" ||
          !/^(?!0{32})[0-9a-f]{32}$/u.test(page.lastOperation) ||
          (page.lastOperation === intent.operation && value !== revision))
      )
        return false;
      // The next Check cannot go back before a checked current page.
      submission.latestBassReadRevision = value;
      return true;
    };
    const observeOrigin = (page: Page) => {
      if (
        page.staff === request.staff &&
        page.voice === request.voice &&
        matchesDialogEdit(submission, page, false, "original")
      ) {
        // A current origin read can correct the landing without replacing the receipt or resubmitting.
        submission.observedBassAddition = preserveBarContextDirty(
          page,
          submission.observedBassAddition?.project?.dirty === true,
        );
      }
    };

    let active = submission.answer;
    if (active instanceof CallError || (active?.reply.result === "stale" && submission.pending > 0))
      return consumeAnswer() ?? uncertain;
    let originalRead: Page | null = null;
    if (!active && !submission.observedBassAddition) {
      originalRead = await readOrigin();
      const settled = consumeAnswer();
      if (settled) return settled;
      if (originalRead && recordRead(originalRead)) observeOrigin(originalRead);
      active = submission.answer;
    }

    const result = () => consumeAnswer() ?? uncertain;
    if (active instanceof CallError || active?.reply.result === "refused") return result();
    const acknowledged = active?.reply.result === "done" ? active.page : null;
    const observed = submission.observedBassAddition;
    if (!active && !observed) return result();
    const proof = observed ?? acknowledged;
    const landing =
      proof &&
      proof.score.revision === revision &&
      canUseRevision(revision) &&
      structureLanding(action, origin.page, proof);
    if (proof && landing) {
      const wanted = { ...request, ...landing };
      try {
        const page = await withinProjectWait(() => this.#port.read(intent.session, wanted), "No bass page came.");
        const settled = consumeAnswer();
        if (settled) return settled;
        if (
          verifiedRecoveryPage(page, origin.page, wanted, currentStop(origin), validProjectedPage) &&
          (!page.project || typeof page.project.dirty === "boolean") &&
          recordRead(page)
        ) {
          if (
            page.score.revision === revision &&
            JSON.stringify(page.score) === JSON.stringify(proof.score) &&
            matchesDialogEdit(submission, page) &&
            install(
              preserveBarContextDirty(
                page,
                !acknowledged || acknowledged.project?.dirty === true || proof.project?.dirty === true,
              ),
            )
          )
            return { kind: "applied" };
        }
      } catch (error) {
        if (current() && isDialogEditAuthorityError(error)) {
          const blocked = this.#dialogEditAuthorityError(error);
          if (blocked) return blocked;
        }
      }
    }

    const page = !landing && originalRead ? originalRead : await readOrigin();
    const settled = consumeAnswer();
    if (settled) return settled;
    if (!page || !recordRead(page)) return uncertain;
    observeOrigin(page);
    if (
      page.score.revision !== (proof ? revision : intent.expected) &&
      page.lastOperation !== intent.operation &&
      install(page)
    )
      return { kind: "conflict", message: STRUCTURE_CONFLICT };
    return uncertain;
  }

  #dialogEditAuthorityError(error: unknown): TextEditResult | null {
    if (!isDialogEditAuthorityError(error)) return null;
    if (error.reason === "projectUncertain") {
      this.#projectUncertain(error.message);
      return { kind: "blocked", message: error.message };
    }
    this.#loseBarAuthority();
    return { kind: "blocked", message: this.#closedBarsMessage() };
  }

  project = (): ProjectFlow => this.#project;

  /** A local read basis. A Save can replace the head at the same working revision. */
  savedVersionScope = (): string | null => {
    const page = this.#state?.page;
    const flow = this.#project;
    if (
      !page?.project ||
      !this.#port.project ||
      flow.status !== "ready" ||
      flow.busy ||
      flow.prompt ||
      this.#projectOpen ||
      this.#recoveryDecision ||
      this.#documentClose ||
      this.#importDecision ||
      this.#opening ||
      this.#barOwnerRetired
    ) {
      return null;
    }
    const { session, revision } = page.score;
    return JSON.stringify([session, revision, page.project.id, this.#savedVersionEpoch]);
  };

  savedVersions(scope: string, ownsPanel: () => boolean): SavedVersions | null {
    const current = () => ownsPanel() && this.savedVersionScope() === scope;
    if (!current()) return null;
    const warning = this.#project.restoreHeadWarning;
    return new SavedVersions(savedVersionReads(this.#port), this.#projectTarget(), current, (list) => {
      if (
        warning &&
        this.#project.restoreHeadWarning === warning &&
        current() &&
        this.#state?.page.project?.id === warning.id &&
        list.session === warning.session &&
        list.head &&
        list.head.slice(0, 32) === warning.head.slice(0, 32) &&
        list.head > warning.head
      ) {
        this.#showProject({ restoreHeadWarning: null });
      }
    });
  }

  subscribeRestoreAvailability = (listener: () => void): (() => void) => {
    const stopInput = this.subscribeBeatAvailability(listener);
    const stopPlayback = this.subscribePlayback(listener);
    return () => {
      stopInput();
      stopPlayback();
    };
  };

  setRestoreSheetPointer(held: boolean): void {
    if (this.#sheetPointerHeld === held) return;
    this.#sheetPointerHeld = held;
    this.#notifyInputAvailability();
  }

  restoreAvailable = (): boolean =>
    this.savedVersionScope() !== null &&
    !this.#project.restoreHeadWarning &&
    !this.#projectBlock() &&
    !this.#inputBlock("restoring a Save") &&
    !this.#state?.barDecision &&
    !this.#clipboard.pending &&
    !this.#passageQueued &&
    !this.#sectionReading &&
    !this.#voiceReading &&
    !this.#beatRead &&
    !this.#accepting &&
    !this.#sheetPointerHeld &&
    this.#transport.phase !== "starting" &&
    this.#transport.phase !== "playing";

  /** The live Editor takes the exact write before the panel's read epoch is retired. */
  restoreSavedVersion(scope: string, selection: RestoreSelection, ownsTarget: () => boolean): Promise<boolean> {
    const page = this.#state?.page;
    if (
      !page?.project ||
      !ownsTarget() ||
      !this.restoreAvailable() ||
      scope !== this.savedVersionScope() ||
      !sameAuthority(page.score, selection)
    ) {
      return Promise.resolve(false);
    }
    const request = restoreVersionCall(selection, page.project.id, newOperation(), this.#request(this.#caretRequest()));
    const submission = new PendingRestore(
      request,
      page,
      (received) => {
        const source = this.#state?.page.score ?? page.score;
        return (
          verifiedPageEnvelope(received, request.session, request.revision) &&
          (!this.#documents || validDocumentPage(received)) &&
          (!sameAuthority(received.score, source) ||
            (validRepeatWindow(received.score) && repeatWindowsAgree(source, received.score)))
        );
      },
      (outcome) => this.#restoreChanged(submission, outcome),
    );
    this.#restore = { submission, ownsTarget, number: selection.source.number };
    return this.#runRestore(submission);
  }

  checkRestoreResult(): Promise<boolean> {
    const submission = this.#restore?.submission;
    const state = submission?.state();
    if (!submission || state?.kind !== "unknown" || !state.canCheck) return Promise.resolve(false);
    return this.#runRestore(submission);
  }

  retireRestore(): void {
    const restore = this.#restore;
    if (!restore) return;
    this.#restore = null;
    restore.submission.retire();
    this.#showProject({ status: "restoreUnavailable", restore: null, error: RESTORE_UNAVAILABLE });
  }

  #runRestore(submission: PendingRestore): Promise<boolean> {
    return this.#projectAction(
      "restoring a Save",
      async (call) => {
        if (this.#restore?.submission !== submission) return;
        if (!this.#restore.ownsTarget()) {
          this.retireRestore();
          return;
        }
        await submission.send(call);
      },
      "retryRestore",
    );
  }

  #restoreChanged(submission: PendingRestore, outcome: RestoreAttemptState): void {
    const restore = this.#restore;
    if (restore?.submission !== submission) return;
    if (!restore.ownsTarget()) {
      this.retireRestore();
      return;
    }
    if (outcome.kind === "checking") {
      this.#showProject({ status: "retryRestore", restore: "checking" });
    } else if (outcome.kind === "unknown") {
      const error = outcome.canCheck
        ? `${RESTORE_UNKNOWN} ${RESTORE_RECOVERY}`
        : `Both Restore requests are still pending. Wait for a reply. ${RESTORE_RECOVERY}`;
      this.#showProject({ status: "retryRestore", restore: outcome.canCheck ? "retry" : "waiting", error });
    } else if (outcome.kind === "accepted" || outcome.kind === "refused" || outcome.kind === "unavailable") {
      // The transport can reply after the action's local wait finishes. Only the editor queue installs its result.
      void this.#enqueue(async () => this.#settleRestore(restore, outcome), false);
    }
  }

  #settleRestore(restore: EditorRestore, outcome: RestoreAttemptState): void {
    if (this.#restore !== restore) return;
    const { request } = restore.submission;
    const current = this.#state?.page;
    if (!restore.ownsTarget() || current?.score.session !== request.session || current.project?.id !== request.id) {
      this.retireRestore();
      return;
    }
    this.#restore = null;
    if (outcome.kind === "unavailable") {
      if (outcome.error.reason === "projectUncertain") {
        this.#projectUncertain(outcome.error.message);
      } else {
        this.#barOwnerRetired = true;
        this.#showProject({ status: "restoreUnavailable", restore: null, error: RESTORE_UNAVAILABLE });
      }
      return;
    }
    if (outcome.kind === "refused") {
      if (outcome.error.reason === "staleSavedHead") {
        const { session, id, head } = request;
        this.#showProject({
          status: "ready",
          restore: null,
          restoreHeadWarning: { session, id, head, message: outcome.error.message },
          error: null,
        });
      } else {
        this.#showProject({ status: "ready", restore: null, error: outcome.error.message });
      }
      return;
    }
    if (outcome.kind !== "accepted") return;
    const { page, reply } = outcome.result;
    if (page.score.revision === current.score.revision) {
      // A Save can update the writer at the same working revision. Keep the local editing position and history.
      if (page.project && page.project.dirty !== current.project.dirty)
        this.#update({ page: { ...current, project: page.project } });
    } else if (revisionAtLeast(page.score.revision, current.score.revision)) {
      this.#showRestoredPage(page);
    }
    const historical = reply.revision !== this.#state?.page.score.revision;
    const text =
      reply.change.kind === "edited"
        ? `Save ${restore.number} restored.`
        : historical
          ? `Save ${restore.number} matched when Restore ran. The working score has since changed.`
          : `The working score already matched Save ${restore.number}.`;
    this.#showProject({ status: "ready", restore: null, error: null, notice: { text, restore: true } });
  }

  #showRestoredPage(page: Page): void {
    const before = this.#now();
    const instrument = activePart(page)?.instrument;
    const fretted = instrument?.kind === "fretted";
    const view = fretted ? (isFretted(before) ? before.view : "tab") : "staff";
    const string = fretted ? Math.min(before.string, instrument.strings.length) : 1;
    const shown = { ...before, page, caret: page.caret, view, string };
    const position = { ...shown, place: nearestPlace(currentBar(shown).ladder, shown.place) };
    const preferred = selectedNote(position);
    const validString = (value: number | undefined) =>
      fretted && instrument.strings.some(({ string }) => string === value);
    const wanted = view === "staff" || validString(preferred?.stop?.string) ? preferred?.note : undefined;
    const selection = caretNotePlacement(position, wanted);
    this.#inputOwner = Symbol();
    this.#presentation = Symbol();
    this.#lostMoves += 1;
    this.#lostTargetThrough = this.#lastGesture;
    this.#pendingClick = null;
    this.#waitingUndo = null;
    this.#show(page, page.caret, {
      range: null,
      barDecision: null,
      barNotice: null,
      noteInputRevision: page.score.revision,
      typed: "",
      problem: null,
      waiting: 0,
      view,
      place: position.place,
      ...selection,
      string: validString(selection.string) ? selection.string : string,
    });
  }

  #showProject(change: Partial<ProjectFlow>): void {
    // Retire history synchronously before a project action can change the writer or its head.
    if (change.busy && !this.#project.busy) this.#savedVersionEpoch += 1;
    this.#project = { ...this.#project, ...change };
    this.#suspendBlockedFollow();
    for (const listener of this.#listeners) listener();
  }

  subscribePlayback = (listener: () => void): (() => void) => {
    this.#playbackListeners.add(listener);
    return () => this.#playbackListeners.delete(listener);
  };

  playback = (): Transport => this.#transport;

  subscribeFollow = (listener: () => void): (() => void) => this.#follow.subscribe(listener);

  follow = () => this.#follow.snapshot();

  setFollowing(enabled: boolean): void {
    if (enabled && !this.followAvailable()) return;
    if (this.#follow.setEnabled(enabled) && enabled) this.#updateFollow();
  }

  #suspendBlockedFollow(): void {
    if (this.#follow.snapshot()?.enabled && !this.followAvailable()) this.#follow.setEnabled(false);
  }

  /** The sheet supplies the live drawing that can authorize a buffered fret during preview. */
  bindDraftVisibility(visible: (target: EditorState) => boolean): () => void {
    this.#draftVisible = visible;
    return () => {
      if (this.#draftVisible === visible) this.#draftVisible = null;
    };
  }

  #guardsDraft(): boolean {
    return this.#follow.snapshot() !== null && this.#draftVisible !== null;
  }

  #canEnterDraft(target: EditorState, guardDraft: boolean): boolean {
    return !(guardDraft || this.#previewDraft) || this.#draftVisible?.(target) === true;
  }

  failFollowPage(id: number, message: string): void {
    this.#follow.fail(id, message);
  }

  #updateFollow(): void {
    const { phase, bar, loopTarget } = this.#transport;
    const active = phase === "playing" || phase === "starting";
    this.#follow.update(
      active ? (this.#playback?.id ?? null) : null,
      this.#state,
      phase === "playing" ? bar : null,
      loopTarget ? [loopTarget.from, loopTarget.to] : [],
    );
  }

  subscribeLevel = (listener: () => void): (() => void) => {
    this.#levelListeners.add(listener);
    return () => this.#levelListeners.delete(listener);
  };

  previewLevel = (): PreviewLevel => this.#level;

  trackPreview(source: ScoreWindow, part: Name): TrackPreview | undefined {
    if (source === this.#state?.page.score) return this.#trackPreviews.forPart(part);
  }

  /** Sets the window's preview gain as an integer percentage. */
  setPreviewVolume(percent: number): void {
    if (!Number.isFinite(percent)) return;
    const volume = Math.round(Math.max(0, Math.min(100, percent)));
    if (volume !== this.#level.volume) this.#updatePreviewLevel({ ...this.#level, volume });
  }

  togglePreviewMute(): void {
    this.#updatePreviewLevel({ ...this.#level, muted: !this.#level.muted });
  }

  #previewGain(): number {
    return this.#level.muted ? 0 : this.#level.volume / 100;
  }

  #updatePreviewLevel(level: PreviewLevel): void {
    const previous = this.#previewGain();
    this.#level = level;
    const gain = this.#previewGain();
    if (gain !== previous) this.#playback?.player?.setLevel?.(gain);
    for (const listener of this.#levelListeners) listener();
  }

  #showPlayback(state: Transport): void {
    if (state.phase === "error" && this.#transport.phase !== "error") {
      this.#invalidateList();
      this.#clearReadyProjectFeedback();
    }
    const previous = this.#transport;
    this.#transport = state;
    if (previous.phase !== state.phase || previous.bar !== state.bar) this.#updateFollow();
    for (const listener of this.#playbackListeners) listener();
  }

  setPreviewSpeed(speed: number): void {
    const current = this.#transport;
    if (
      !this.#state ||
      !isPreviewSpeed(speed) ||
      speed === current.speed ||
      current.phase === "starting" ||
      current.phase === "playing"
    ) {
      return;
    }
    this.#showPlayback({ ...current, speed });
  }

  togglePracticeClick(tool: Exclude<PreviewClick, "both">): void {
    const current = this.#transport;
    if (!this.#state || current.phase === "starting" || current.phase === "playing") return;
    this.#showPlayback({ ...current, [tool]: !current[tool] });
  }

  toggleLoop(): void {
    if (this.#refuseBeatCommand()) return;
    if (this.#transport.phase === "starting" || this.#transport.phase === "playing") return;
    this.#showPlayback({ ...this.#transport, loop: !this.#transport.loop });
  }

  togglePlayback(): void {
    if (this.#transport.phase === "playing" || this.#transport.phase === "starting") this.stopPlayback();
    else void this.play();
  }

  /** Called directly by the transport gesture so audio activation reaches the player. */
  play(): Promise<void> {
    if (this.#scoreExport.state()) return Promise.resolve();
    if (this.#restore || this.#project.status === "retryRestore" || this.#project.status === "restoreUnavailable") {
      this.reportPendingRestore();
      return Promise.resolve();
    }
    if (this.#refuseBeatCommand()) return Promise.resolve();
    this.#invalidateList();
    this.#clearReadyProjectFeedback();
    this.stopPlayback();
    const state = this.#state;
    const port = this.#port;
    if (!state || !port.preview) {
      this.#playbackError("MIDI preview is unavailable in this window.");
      return Promise.resolve();
    }
    const blocked =
      this.#projectBlock() ??
      (this.#project.prompt ? "Finish the open project decision before playing." : this.#inputBlock("playing"));
    if (blocked) {
      this.#playbackError(blocked);
      return Promise.resolve();
    }
    const { loop, speed, countIn, metronome } = this.#transport;
    const click = countIn && metronome ? "both" : countIn ? "countIn" : metronome ? "metronome" : undefined;
    const target = loop ? barTarget(state) : null;
    const { session, revision } = target ?? state.page.score;
    const startBar = target?.from.number ?? currentStop(state).number;
    const mode = target && target.to.number !== startBar ? { throughBar: target.to.number } : loop;
    const owner: { id: number; player?: PreviewPlayer } = { id: ++this.#nextPlay };
    this.#playback = owner;
    try {
      const player = this.#makePlayer(port.preview.bind(port), (update) => {
        const current = this.#state?.page.score;
        if (this.#playback === owner && current?.session === session && current.revision === revision) {
          const active = update.phase === "starting" || update.phase === "playing";
          this.#showPlayback({
            ...update,
            speed,
            loop,
            countIn,
            metronome,
            ...(active && target ? { loopTarget: target } : {}),
          });
        }
      });
      owner.player = player;
      player.setTrackMix?.(this.#trackPreviews.mix);
      const gain = this.#previewGain();
      if (gain !== 1) player.setLevel?.(gain);
      const playing = click
        ? player.play(session, revision, startBar, mode, speed, click)
        : player.play(session, revision, startBar, mode, speed);
      return playing.catch((error: unknown) => {
        if (this.#playback === owner) this.#playbackError(messageOf(error));
      });
    } catch (error) {
      if (this.#playback === owner) this.#playbackError(messageOf(error));
      return Promise.resolve();
    }
  }

  stopPlayback(): void {
    const old = this.#playback;
    this.#playback = null;
    old?.player?.dispose();
    if (this.#transport.phase !== "idle") {
      const { loop, speed, countIn, metronome } = this.#transport;
      this.#showPlayback({ ...STOPPED, loop, speed, countIn, metronome });
    }
  }

  #playbackError(message: string): void {
    this.stopPlayback();
    this.#showPlayback({
      ...this.#transport,
      phase: "error",
      message,
    });
  }

  #inputBlock(action: string, allowRetired = false, allowedPending = 0): string | null {
    if (this.#techniqueSubmission) return this.#pending > 0 ? TECHNIQUE_WAIT : TECHNIQUE_UNKNOWN;
    if (this.#passageSubmission) return passageWait(this.#passageSubmission);
    if (this.#barSubmission) return "Check the previous bar action before continuing.";
    if (this.#barOwnerRetired && !allowRetired) return this.#closedBarsMessage();
    if (this.#state?.typed) return `Press Enter to finish the fret or Escape to cancel it before ${action}.`;
    if (this.#answer) return `Answer the current score question before ${action}.`;
    if (this.#importDecision) return `Check the pending import result before ${action}.`;
    if (this.#pending > allowedPending) return `Wait for the current score action to finish before ${action}.`;
    return null;
  }

  #projectBlock(
    allowed: ProjectFlow["status"] | "dialogDraft" | "projectOpen" | "scoreExport" = "ready",
  ): string | null {
    if (this.#techniqueSubmission) return this.#pending > 0 ? TECHNIQUE_WAIT : TECHNIQUE_UNKNOWN;
    if (this.#scoreExport.state() && allowed !== "scoreExport") return "Finish the open score export first.";
    if (this.#project.status === "restoreUnavailable") return RESTORE_UNAVAILABLE;
    if ((this.#restore || this.#project.status === "retryRestore") && allowed !== "retryRestore")
      return this.#project.restore === "checking" ? RESTORE_WAIT : RESTORE_UNKNOWN;
    if (this.#dialogDraft && allowed !== "dialogDraft")
      return `Apply or cancel the draft for ${draftName(this.#dialogDraft.basis)} first.`;
    if (this.#project.busy) return "Wait for the current project action to finish.";
    if (this.#projectOpen && allowed !== "projectOpen")
      return `Check the pending Open for Project ${this.#projectOpen.id} first.`;
    if (this.#project.status === "uncertain" && allowed !== "uncertain")
      return "Project storage is uncertain. Leave the project for recovery to continue.";
    if (this.#project.status === "retrySave" && allowed !== "retrySave")
      return "The Save result is unknown. Check the same Save before continuing.";
    return null;
  }

  #clearReadyProjectFeedback(): void {
    const { status, busy, prompt, error, notice } = this.#project;
    if (status === "ready" && !busy && !prompt && (error || notice)) {
      this.#showProject({ error: null, notice: null });
    }
  }

  #projectRefusal(error: string): void {
    // Keep recovery instructions when an unrelated action is refused.
    if (this.#project.status === "ready" || !this.#project.error) this.#showProject({ error, notice: null });
  }

  #replacementBlock(): string | null {
    if (this.#state?.page.project?.dirty) return "Save or Close the current project before opening another score.";
    return null;
  }

  #requireProjectCall(): NonNullable<SessionPort["project"]> {
    if (!this.#port.project) throw new Error("The project library is unavailable in this window.");
    return this.#port.project.bind(this.#port);
  }

  #projectTarget() {
    const { session, revision } = this.#now().page.score;
    return { session, revision };
  }

  /** One musician decision per request. A project error never counts as a successful transition. */
  async #projectAction(
    action: string,
    work: (call: NonNullable<SessionPort["project"]>) => Promise<void>,
    allowed: ProjectFlow["status"] | "projectOpen" = "ready",
  ): Promise<boolean> {
    if (!this.#state) return false;
    this.#invalidateList();
    const blocked = this.#projectBlock(allowed) ?? this.#inputBlock(action);
    if (blocked) {
      this.#projectRefusal(blocked);
      return false;
    }
    this.#showProject({ busy: true, error: null, notice: null });
    try {
      await this.#enqueue(() => work(this.#requireProjectCall()), false);
      return true;
    } catch (error) {
      if (error instanceof CallError && error.reason === "projectUncertain" && !this.#recoveryDecision)
        this.#projectUncertain(error.message);
      else this.#showProject({ error: messageOf(error) });
      return false;
    } finally {
      this.#showProject({ busy: false });
    }
  }

  #projectUncertain(error: string): void {
    this.#invalidateList();
    this.stopPlayback();
    this.#saveRetry = null;
    this.#showProject({ status: "uncertain", prompt: null, restore: null, error });
  }

  listProjects(): Promise<void> {
    if (this.#listing) return this.#listing;
    if (!this.#state || this.#projectBlock() || this.#project.prompt || this.#importDecision) {
      return Promise.resolve();
    }
    const target = this.#projectTarget();
    // Listing never owns editor input. Only this lookup can publish its reply.
    const task = Promise.resolve().then(async () => {
      if (this.#listing !== task) return;
      try {
        const answer = await withinProjectWait(
          () => this.#requireProjectCall()({ ...target, action: "list" }),
          "The project list did not arrive. List projects again to retry.",
        );
        if (this.#listing !== task) return;
        if (answer.kind !== "list") throw new Error("The project library sent an unexpected reply. Try again.");
        this.#showProject({ ids: answer.ids });
      } catch (error) {
        if (this.#listing === task) this.#showProject({ error: messageOf(error) });
      } finally {
        if (this.#listing === task) this.#invalidateList();
      }
    });
    this.#listing = task;
    this.#showProject({ listing: true, error: null });
    return task;
  }

  #invalidateList(): void {
    if (!this.#listing) return;
    this.#listing = null;
    this.#showProject({ listing: false });
  }

  async openProject(id: string): Promise<void> {
    if (this.#project.prompt || (this.#projectOpen && this.#projectOpen.id !== id)) return;
    await this.#projectAction(
      "opening a project",
      async (call) => {
        const blocked = this.#documents ? null : this.#replacementBlock();
        if (blocked) throw new Error(blocked);
        const request = this.#projectOpen ?? { ...this.#projectTarget(), action: "open", id };
        this.stopPlayback();
        if (!this.#documents) {
          await this.#takeProjectOpen(await call(request), id);
          return;
        }

        let readReply = false;
        try {
          const answer = await withinProjectWait(() => call(request), "No project Open reply came.");
          readReply = true;
          await this.#takeProjectOpen(answer, id);
          this.#projectOpen = null;
          this.#showProject({ openRetryId: null });
        } catch (error) {
          if (!readReply && error instanceof CallError && !lostSaveAuthority(error.reason)) {
            this.#projectOpen = null;
            this.#showProject({ openRetryId: null });
            throw new Error(error.message);
          }
          this.#projectOpen = request;
          this.#showProject({ openRetryId: id });
          throw new Error(`The Open result for Project ${id} is unknown. Use Check Project Open result to continue.`);
        }
      },
      "projectOpen",
    );
  }

  async #takeProjectOpen(answer: ProjectResult, id: string): Promise<void> {
    if (answer.kind === "recovery" && answer.id === id && answer.token) {
      this.#showProject({ prompt: { kind: "recovery", offer: answer } });
    } else if (answer.kind === "existing" && answer.id === id && answer.session && this.#documents) {
      await this.#documents.existing(this, id, answer.session);
    } else {
      this.#takeOpened(answer, id);
    }
  }

  async resolveRecovery(action: "recover" | "dismiss" | "discardRecovery"): Promise<void> {
    const prompt = this.#project.prompt;
    if (prompt?.kind !== "recovery" || this.#recoveryDecision) return;
    const { id, token, hasSaved } = prompt.offer;
    await this.#projectAction("deciding on recovery", async (call) => {
      const request = { ...this.#projectTarget(), id, token };
      const decision =
        action === "discardRecovery"
          ? ({ ...request, action, operation: newOperation() } as const)
          : ({ ...request, action } as const);
      if (this.#documents) {
        this.#recoveryDecision = decision;
        await this.#finishRecovery(call, decision, hasSaved);
        return;
      }
      try {
        this.#takeRecovery(await call(decision), decision, hasSaved);
      } finally {
        this.#showProject({ prompt: null });
      }
    });
  }

  async retryRecovery(): Promise<void> {
    const decision = this.#recoveryDecision;
    const prompt = this.#project.prompt;
    if (!decision || prompt?.kind !== "recovery") return;
    await this.#projectAction("checking recovery", (call) =>
      this.#finishRecovery(call, decision, prompt.offer.hasSaved),
    );
  }

  async #finishRecovery(
    call: NonNullable<SessionPort["project"]>,
    decision: RecoveryCall,
    hasSaved: boolean,
  ): Promise<void> {
    try {
      const answer = await withinProjectWait(() => call(decision), "No recovery decision reply came.");
      this.#takeRecovery(answer, decision, hasSaved);
      this.#recoveryDecision = null;
      this.#showProject({ prompt: null, recoveryRetry: false });
    } catch (error) {
      if (error instanceof CallError && error.reason === "staleRevision") {
        this.#recoveryDecision = null;
        const refreshed = await this.#refreshLifecycleOwner(decision);
        this.#showProject({ prompt: null, recoveryRetry: false });
        throw new Error(
          refreshed
            ? "The score changed. Open the project again for a new recovery decision."
            : "The score changed and its current page could not be refreshed. Open the project again once the score has been refreshed.",
        );
      }
      if (error instanceof CallError && !unknownLifecycleReply(error.reason)) {
        this.#recoveryDecision = null;
        this.#showProject({ prompt: null, recoveryRetry: false });
        throw error;
      }
      this.#showProject({ recoveryRetry: true });
      throw new Error("The recovery decision is unknown. Use Check recovery result to retry the same decision.");
    }
  }

  #takeRecovery(answer: ProjectResult, { action, id }: RecoveryCall, hasSaved: boolean): void {
    if (action === "dismiss" || (action === "discardRecovery" && !hasSaved)) {
      if (answer.kind !== "cancelled") throw new Error("The recovery decision sent an unexpected reply.");
    } else {
      this.#takeOpened(answer, id);
    }
  }

  async saveProject(): Promise<void> {
    await this.saveDocument();
  }

  saveDocument(): Promise<boolean> {
    if (this.#project.prompt) return Promise.resolve(false);
    return this.#projectAction("saving", (call) => this.#save(call), "retrySave");
  }

  async #save(call: NonNullable<SessionPort["project"]>): Promise<void> {
    const target = this.#projectTarget();
    const id = this.#now().page.project?.id;
    const retry = this.#saveRetry;
    const request = retry ?? { ...target, action: "save", operation: newOperation() };
    if (target.session !== request.session || target.revision !== request.revision)
      throw new Error(SAVE_AUTHORITY_LOST);
    try {
      const answer = await withinProjectWait(() => call(request), "No Save answer came.");
      if (
        answer.kind !== "saved" ||
        !/^[1-9]\d*$/.test(answer.project.id) ||
        typeof answer.project.dirty !== "boolean" ||
        (id !== undefined && answer.project.id !== id) ||
        !/^[0-9a-f]{48}$/.test(answer.version)
      ) {
        throw new Error("The Save reply did not identify this project and version.");
      }
      this.#saveRetry = null;
      this.#update({ page: { ...this.#now().page, project: answer.project } });
      this.#showProject({
        status: "ready",
        ids: null,
        notice: { text: `Project ${answer.project.id} saved.`, quiet: true },
      });
    } catch (error) {
      if (retry && error instanceof CallError && lostSaveAuthority(error.reason)) {
        // The reply did not come from the authority that can resolve this request.
        throw new Error(SAVE_AUTHORITY_LOST);
      }
      await this.#reconcileProject(target);
      if (error instanceof CallError) {
        if (error.reason !== "projectUncertain") {
          this.#saveRetry = null;
          this.#showProject({ status: "ready" });
        }
        throw error;
      }
      this.#saveRetry = request;
      this.#showProject({ status: "retrySave" });
      throw new Error("The Save result is unknown. Use Check Save result to check the same request.");
    }
  }

  /** Refreshes only storage status. The drawing, local input, caret and selection stay where they were. */
  async #reconcileProject({ session, revision }: Pick<ScoreWindow, "session" | "revision">): Promise<void> {
    const page = await withinProjectWait(
      () => this.#port.read(session, this.#request(this.#caretRequest())),
      "No project status came.",
    ).catch(() => null);
    const current = this.#now().page;
    if (
      page?.project &&
      (!this.#documents || validDocumentPage(page)) &&
      validScoreBends(page.score) &&
      validScoreFrettedTechniques(page.score) &&
      validRepeatWindow(page.score) &&
      repeatWindowsAgree(current.score, page.score) &&
      (!current.project || current.project.id === page.project.id) &&
      page.score.session === session &&
      page.score.revision === revision &&
      current.score.session === session &&
      current.score.revision === revision
    ) {
      this.#update({ page: { ...current, project: page.project, clipboard: page.clipboard ?? null } });
    }
  }

  async closeProject(): Promise<void> {
    if (this.#documents) return;
    this.#invalidateList();
    this.stopPlayback();
    if (this.#project.prompt) return Promise.resolve();
    const blocked = this.#projectBlock() ?? this.#inputBlock("closing a project");
    if (blocked) {
      this.#projectRefusal(blocked);
      return Promise.resolve();
    }
    const project = this.#state?.page.project;
    if (!project) return Promise.resolve();
    if (project.dirty) {
      this.#showProject({ prompt: { kind: "close" }, error: null, notice: null });
      return Promise.resolve();
    }
    await this.#projectAction("closing a project", (call) => this.#close(call, false));
  }

  async resolveClose(action: "save" | "discard" | "cancel"): Promise<void> {
    if (this.#project.prompt?.kind !== "close" || this.#project.busy) return Promise.resolve();
    this.#showProject({ prompt: null });
    if (action === "cancel") return Promise.resolve();
    await this.#projectAction("closing a project", async (call) => {
      if (action === "save") await this.#save(call);
      await this.#close(call, action === "discard");
    });
  }

  async #close(call: NonNullable<SessionPort["project"]>, discard: boolean): Promise<void> {
    this.#takeOpened(
      await call({ ...this.#projectTarget(), action: "closeProject", discard, operation: newOperation() }),
      null,
    );
    this.#showProject({ notice: { text: "Project closed. You can close the window." } });
  }

  async leaveUncertainProject(): Promise<void> {
    if (this.#documents) return;
    if (this.#project.status !== "uncertain") return Promise.resolve();
    this.stopPlayback();
    await this.#projectAction(
      "leaving for recovery",
      async (call) => {
        this.#takeOpened(await call({ ...this.#projectTarget(), action: "leaveUncertain" }), null);
        this.#showProject({
          notice: { text: "Project left for recovery. Open it again to check the work on disk." },
        });
      },
      "uncertain",
    );
  }

  #takeOpened(answer: ProjectResult, id: string | null): void {
    if (
      answer.kind !== "opened" ||
      answer.id !== id ||
      (answer.page.project?.id ?? null) !== id ||
      answer.page.score.session === this.#projectTarget().session
    ) {
      throw new Error("The project reply did not identify a fresh score. The current score is still displayed.");
    }
    if (this.#documents) this.#documents.opened(this, "project", answer.page);
    else this.#showOpened(id === null ? "guitar" : "project", answer.page);
  }

  get imports(): ImportUpload | undefined {
    return this.#port.imports;
  }

  /** Import must never settle unresolved notes, choices or queued edits on the musician's behalf. */
  requireIdleForImport(accepting = false): void {
    const blocked = this.#projectBlock() ?? (accepting && !this.#documents ? this.#replacementBlock() : null);
    if (blocked) throw new Error(blocked);
    if (
      !this.#state ||
      this.#pending > 0 ||
      this.#answer ||
      this.#state.typed !== "" ||
      this.#importDecision ||
      this.#barSubmission ||
      this.#passageQueued ||
      this.#passageSubmission ||
      this.#barOwnerRetired ||
      this.#project.prompt
    )
      throw new Error("Finish or cancel the current input before importing a score.");
  }

  /** Issues the selection before waiting for its upload token. */
  startImport(
    name: string,
    size: number,
    controller: AbortController,
  ): { readonly selection: ImportSelection; readonly reply: ReturnType<typeof startScore> } {
    this.requireIdleForImport();
    const port = this.#port.imports;
    if (!port) throw new Error("Import is unavailable in this window.");
    if (this.#importGeneration === LAST_IMPORT_GENERATION)
      throw new Error("Open a new score before choosing another file.");
    const { session, revision } = this.#now().page.score;
    this.#importGeneration += 1n;
    const selection = { session, revision, generation: this.#importGeneration.toString() };
    return { selection, reply: startScore({ ...selection, name, size }, port, controller) };
  }

  async acceptImport(token: string, displayName?: string): Promise<ImportAccepted> {
    const port = this.#port.imports;
    if (!port) throw new Error("Import is unavailable in this window.");
    if (this.#accepting || (this.#importDecision && this.#importDecision.token !== token))
      throw new Error("An import decision is already in progress.");
    if (!this.#importDecision) {
      this.requireIdleForImport(true);
      this.#importDecision = { token, operation: newOperation() };
    }

    this.#invalidateList();
    this.stopPlayback();
    this.#accepting = true;
    try {
      const { operation } = this.#importDecision;
      const { session } = this.#now().page.score;
      for (let attempt = 0; attempt < 3; attempt += 1) {
        let timer: ReturnType<typeof setTimeout> | undefined;
        try {
          // Retiring a reply wait leaves the Rust decision intact. A retry sends the same intent.
          const deadline = new Promise<never>((_, reject) => {
            timer = setTimeout(() => reject(new ImportReplyLost()), IMPORT_REPLY_MS);
          });
          const result = await Promise.race([port.accept(token, operation), deadline]);
          const { receipt, page } = result;
          if (receipt.token !== token || receipt.operation !== operation || receipt.session === session) continue;
          if (page && page.score.session !== receipt.session) continue;
          if (page) {
            if (this.#documents) this.#documents.opened(this, "imported", page, displayName);
            else this.#showOpened("imported", page);
          }
          this.#importDecision = null;
          return result;
        } catch (error) {
          if (error instanceof Error && "reason" in error) {
            this.#importDecision = null;
            throw error;
          }
        } finally {
          clearTimeout(timer);
        }
      }
      throw new ImportReplyLost();
    } finally {
      this.#accepting = false;
    }
  }

  /** Opens an example in a fresh document or replaces the legacy session. */
  open(score: ScoreChoice): Promise<void> {
    this.cancelBeatExtension();
    if (this.#documents) return this.#openDocument(score);
    this.#invalidateList();
    if (this.#importDecision) return Promise.reject(new ImportReplyLost());
    const blocked =
      this.#projectBlock() ??
      this.#replacementBlock() ??
      (this.#barSubmission ? "Check the previous bar action before opening another score." : null) ??
      (this.#passageSubmission ? passageWait(this.#passageSubmission) : null) ??
      (this.#state?.page.project ? this.#inputBlock("opening another score", true) : null);
    if (blocked || this.#project.prompt) {
      const error = blocked ?? "Decide how to leave the current project first.";
      this.#projectRefusal(error);
      return Promise.reject(new Error(error));
    }
    this.stopPlayback();
    this.#opening += 1;
    this.#answer?.(null);
    return this.#enqueue(async () => {
      this.#opening -= 1;
      const blocked = this.#replacementBlock();
      if (blocked) throw new Error(blocked);
      const page = await this.#reach(() => this.#port.open(score, openingPage()));
      if (!page) {
        // What was typed since was meant for the score that did not open.
        this.#lostMoves += 1;
        return;
      }
      this.#showOpened(score, page);
    });
  }

  async #openDocument(score: ScoreChoice): Promise<void> {
    if (this.#state) throw new Error("A score is already open in this document.");
    this.#documentOpening ??= { score, operation: newOperation() };
    const pending = this.#documentOpening;
    if (pending.score !== score) throw new Error("Check the previous Open result first.");
    const page = await withinProjectWait(
      () => this.#port.open(score, openingPage(), pending.operation),
      "The score did not answer. Check the same Open request.",
    );
    this.attachDocumentPage(score, page);
    this.#documentOpening = null;
  }

  attachDocumentPage(score: EditorState["score"], page: Page): void {
    if (!this.#documents || this.#state || !validDocumentPage(page))
      throw new Error("The reply did not identify a live score document.");
    this.#showOpened(score, page);
  }

  documentBlock(action: "switch" | "close"): DocumentBlock | null {
    if (this.#restore || this.#project.status === "retryRestore") {
      return { kind: "restore", message: this.#project.restore === "checking" ? RESTORE_WAIT : RESTORE_UNKNOWN };
    }
    if (action === "close" && this.#project.status === "restoreUnavailable")
      return { kind: "restore", message: RESTORE_UNAVAILABLE };
    const submission = this.#passageSubmission;
    if (submission && submission.intent.action.passage.command !== "copy") {
      return { kind: "passage", message: passageWait(submission) };
    }
    if (this.#passageQueued && !submission) return { kind: "passage", message: PASSAGE_WAITING };
    const switching = this.#documentSwitchMessage();
    if (switching) return { kind: "other", message: switching };
    if (action === "switch") return null;
    if (this.#project.status === "retrySave") {
      return { kind: "other", message: "Check the pending Save result before closing." };
    }
    if (submission) return { kind: "passage", message: passageWait(submission) };
    const closing = this.#inputBlock("closing the score", true);
    return closing ? { kind: "other", message: closing } : null;
  }

  #documentSwitchMessage(): string | null {
    if (this.#scoreExport.state()) return "Finish the open score export first.";
    if (this.#dialogDraft) return `Apply or cancel the draft for ${draftName(this.#dialogDraft.basis)} first.`;
    if (this.#project.prompt) return "Finish the open project decision first.";
    if (this.#projectOpen) return `Check the pending Open for Project ${this.#projectOpen.id} first.`;
    if (this.#state?.barDecision || this.#answer) return "Finish or cancel the open score decision first.";
    if (this.#vibratoSubmitting) return "Wait for the current vibrato edit to finish.";
    if (this.#transitionSubmitting) return "Wait for the current transition edit to finish.";
    if (this.#techniqueSubmission) return this.#pending > 0 ? TECHNIQUE_WAIT : TECHNIQUE_UNKNOWN;
    if (this.#importDecision) return "Check the pending import result first.";
    if (this.#project.busy || this.#sectionReading || this.#voiceReading)
      return "Wait for the current score action to finish.";
    return null;
  }

  documentSwitchBlock(): string | null {
    return this.documentBlock("switch")?.message ?? null;
  }

  documentCloseBlock(): string | null {
    return this.documentBlock("close")?.message ?? null;
  }

  /** Report a blocked document action within the owning project feedback. */
  reportPendingRestore(): void {
    const blocked = this.documentBlock("close");
    if (blocked?.kind === "restore" && !this.#project.error) this.#showProject({ error: blocked.message });
  }

  /** A refused tab change or Close uses the current passage notice in its owning sheet. */
  reportPendingPassage(): void {
    const submission = this.#passageSubmission;
    if (!submission && !this.#passageQueued) return;
    const message = submission ? passageWait(submission) : PASSAGE_WAITING;
    if (this.#state?.barNotice !== message) this.#barNotice(message);
  }

  get closeResultUnknown(): boolean {
    return this.#documentClose !== null;
  }

  /** A closed session can only be removed when its exact checked reply arrives. */
  async closeDocument(discard: boolean, quit: boolean, leave: boolean): Promise<void> {
    if (!this.#documents || !this.#state) throw new Error("No score document is open.");
    const blocked = this.documentCloseBlock();
    if (blocked) throw new Error(blocked);
    this.stopPlayback();
    this.#invalidateList();
    const target = this.#projectTarget();
    this.#documentClose ??= leave
      ? { ...target, action: "leaveUncertain", operation: newOperation(), ...(quit && { quit }) }
      : { ...target, action: "closeProject", operation: newOperation(), discard, ...(quit && { quit }) };
    const request = this.#documentClose;
    try {
      const call = this.#requireProjectCall();
      const result = await withinProjectWait(() => call(request), "No Close reply came.");
      if (result.kind !== "closed" || result.session !== request.session)
        throw new Error("The Close reply did not identify this document.");
      this.#documentClose = null;
      this.#barOwnerRetired = true;
    } catch (error) {
      if (error instanceof CallError && error.reason === "staleRevision") {
        this.#documentClose = null;
        const refreshed = await this.#refreshLifecycleOwner(request);
        throw new Error(
          refreshed
            ? "The score changed. Close it again to review the current changes."
            : "The score changed and its current page could not be refreshed. Try closing it again.",
        );
      }
      if (error instanceof CallError && !unknownLifecycleReply(error.reason)) {
        this.#documentClose = null;
        if (error.reason === "projectUncertain") this.#projectUncertain(error.message);
        throw error;
      }
      throw new Error("The Close result is unknown. Use Check Close result to retry the same request.");
    }
  }

  /** Close and recovery replay receipts before rejecting stale revisions. Only refresh their live owner. */
  async #refreshLifecycleOwner(target: Authority): Promise<boolean> {
    const before = this.#now();
    if (!sameAuthority(before.page.score, target)) return false;
    const request = this.#request(this.#caretRequest());
    const page = await withinProjectWait(
      () =>
        this.#port.read(target.session, request).catch((error: unknown) => {
          if (!(error instanceof CallError) || error.reason !== "unknownName") throw error;
          return this.#port.read(target.session, {
            ...request,
            caret: { number: currentStop(before).number, onset: "first" },
          });
        }),
      "No current score page came.",
    ).catch(() => undefined);
    if (
      this.#state !== before ||
      !verifiedPage(page, target.session, target.revision) ||
      page.score.revision === target.revision ||
      page.staff !== request.staff ||
      page.voice !== request.voice ||
      !this.#show(page)
    )
      return false;
    this.#select(before.selected);
    return true;
  }

  #showOpened(score: EditorState["score"], page: Page): void {
    if (score === "bass4" && !confirmsBassOpening(page))
      throw new Error("The score did not return the new blank bass.");
    if (!validPageBassClaims(page)) throw new Error("The score returned an invalid bass projection.");
    if (!validScoreBends(page.score)) throw new Error("The score returned invalid bends.");
    if (!validScoreFrettedTechniques(page.score)) throw new Error("The score returned invalid techniques.");
    if (!validRepeatWindow(page.score) || !validRepeatTransitions(page.score))
      throw new Error("The score returned an invalid repeat projection.");
    this.stopPlayback();
    const { speed, countIn, metronome } = this.#transport;
    if (speed !== DEFAULT_PREVIEW_SPEED || countIn || metronome) {
      this.#showPlayback({ ...this.#transport, speed: DEFAULT_PREVIEW_SPEED, countIn: false, metronome: false });
    }
    this.#saveRetry = null;
    if (page.score.session !== this.#state?.page.score.session) {
      this.#importGeneration = 0n;
      const restore = this.#restore;
      this.#restore = null;
      restore?.submission.retire();
    }
    this.#showProject({ ...PROJECT_READY, busy: this.#project.busy });
    this.#lostTargetThrough = 0;
    this.#waitingUndo = null;
    this.#barConfirmation = null;
    this.#passageConfirmation = null;
    this.#pendingTransfer = null;
    this.#barSubmission = null;
    this.#barOwnerRetired = false;
    const instrument = activePart(page)?.instrument;
    const opened: EditorState = {
      score,
      page,
      caret: page.caret,
      view: instrument?.kind === "fretted" ? "tab" : "staff",
      string: 1,
      place: 4,
      selected: null,
      step: QUARTER,
      typed: "",
      problem: null,
      waiting: 0,
    };
    this.#set(
      usesFrettedStaffBounds(page)
        ? { ...opened, place: nearestPlace(currentBar(opened).ladder, opened.place) }
        : opened,
      true,
    );
    this.#select();
  }

  /** Checks the note and queue before the palette gives focus back to the score. */
  canSetTechnique(gesture: TechniqueEdit | VibratoChoice): boolean {
    return (
      !!this.#state &&
      this.techniqueAvailable() &&
      (!isLocalTechniqueEdit(gesture) ||
        (!this.#follow.snapshot()?.page && (!this.#documents || this.#documents.activationOf(this) !== undefined))) &&
      matchesTechnique(this.#state, gesture)
    );
  }

  /** Whether this exact selection still owns the unresolved technique edit. */
  checkingTechniqueFrom(source: EditorState): boolean {
    return this.#techniqueSubmission?.before === source;
  }

  /** Answers the open question or queues a gesture. A supplied painted window binds note input. */
  perform(
    gesture: Gesture,
    admittedWindow?: ScoreWindow,
    stillPlaced?: (state: EditorState) => boolean,
  ): Promise<void> {
    const techniqueSubmission = this.#techniqueSubmission;
    if (techniqueSubmission) {
      if ((gesture.do === "confirm" || gesture.do === "cancel") && this.#pending === 0) {
        const current = this.#techniqueCurrent(techniqueSubmission, this.#documents?.activationOf(this));
        if (current()) {
          return this.#enqueue(() => this.#checkTechnique(techniqueSubmission, current, gesture.do === "confirm"));
        }
      }
      return this.idle();
    }
    if (this.#restore || this.#project.status === "restoreUnavailable") return Promise.resolve();
    if (
      this.#scoreExport.state() ||
      this.#voiceReading ||
      (this.#dialogDraft && locksDialogPlacement(this.#dialogDraft.basis))
    )
      return this.idle();
    const painted = gesture.do === "click" ? gesture.click.score : admittedWindow;
    if (painted && this.#paintedOwners.has(painted) && this.#paintedOwners.get(painted) !== this.#inputOwner)
      return this.idle();
    if (this.#passageQueued || this.#passageSubmission) {
      if (gesture.do === "confirm" && this.#passageSubmission) return this.#retryPassage();
      this.#barNotice(
        this.#passageSubmission ? passageWait(this.#passageSubmission) : "Wait for the current beat action to finish.",
      );
      return Promise.resolve();
    }
    if (gesture.do === "extendBeats") return this.#extendBeats(gesture.by, admittedWindow);
    if (gesture.do === "bars") return this.bars(gesture.command);
    // Enter belongs to the waiting navigation question, not to note entry.
    if (gesture.do === "confirm" && this.#state?.range?.kind === "beats" && this.#state.problem?.kind === "lost") {
      if (this.#decide(gesture)) return this.idle();
    }
    if (SHEET_WRITES.has(gesture.do) && this.#refuseBeatCommand()) return Promise.resolve();
    if (this.#beatRead) {
      if (gesture.do === "cancel") {
        this.clearRange();
        return Promise.resolve();
      }
      this.cancelBeatExtension();
    }
    const techniqueSource = isTechnique(gesture) ? this.#state : null;
    const localTechnique = isLocalTechniqueEdit(gesture);
    const tabTechnique = localTechnique || isVibratoChoice(gesture);
    const techniqueActivation = tabTechnique ? this.#documents?.activationOf(this) : undefined;
    if (tabTechnique && this.#documents && techniqueActivation === undefined) return Promise.resolve();
    const transitionActivation = gesture.do === "transition" ? this.#documents?.activationOf(this) : undefined;
    const dynamicSource = gesture.do === "dynamic" ? this.#state : null;
    if (
      gesture.do === "dynamic" &&
      (!dynamicSource ||
        admittedWindow !== dynamicSource.page.score ||
        !this.dynamicAvailable() ||
        !matchesDynamic(dynamicSource, gesture) ||
        !stillPlaced?.(dynamicSource))
    ) {
      return Promise.resolve();
    }
    if (
      gesture.do === "tie" &&
      (admittedWindow !== gesture.basis.page.score ||
        this.#state !== gesture.basis ||
        !this.tieAvailable() ||
        !matchesTie(gesture.basis, gesture) ||
        !stillPlaced?.(gesture.basis))
    ) {
      return Promise.resolve();
    }
    if (
      gesture.do === "transition" &&
      (admittedWindow !== gesture.basis.page.score ||
        this.#state !== gesture.basis ||
        !this.transitionAvailable() ||
        !matchesTransition(gesture.basis, gesture) ||
        !stillPlaced?.(gesture.basis))
    ) {
      return Promise.resolve();
    }
    if (
      isTechnique(gesture) &&
      (!techniqueSource ||
        admittedWindow !== techniqueSource.page.score ||
        !this.canSetTechnique(gesture) ||
        !stillPlaced?.(techniqueSource))
    ) {
      return Promise.resolve();
    }
    if (gesture.do === "extendBars" || gesture.do === "extendBarsTo" || gesture.do === "selectAllBars") {
      return this.#extendBars(gesture);
    }
    const erasingRange = gesture.do === "eraseDigit" && this.#state?.range ? barTarget(this.#state) : null;
    if (this.#state?.range && (gesture.do === "delete" || (erasingRange && this.#answer && !this.#state.typed))) {
      return this.bars("clear");
    }
    if (this.#barOwnerRetired) return Promise.resolve();
    const barSubmission = this.#barSubmission;
    if (barSubmission?.uncertain && !this.#answer) {
      if (gesture.do === "cancel" && barSubmission.placement && !barSubmission.storageError) {
        this.#finishBars(barSubmission);
        barSubmission.placement.abort();
        this.#barNotice("Bars inserted.");
        return this.idle();
      }
      return this.#queueBarRecovery(gesture.do === "confirm");
    }
    if (this.#project.busy) {
      const message = "Wait for the current project action to finish, then try the score input again.";
      if (this.#state?.problem?.message !== message) this.#update({ problem: { kind: "refused", message } });
      return this.idle();
    }
    if (this.#importDecision || this.#projectBlock() || this.#project.prompt) return this.idle();
    if (!this.#decide(gesture)) {
      const current = this.#state;
      const seen = current?.problem ?? null;
      const paintedRevision = admittedWindow?.revision ?? current?.page.score.revision;
      const paintedPage =
        gesture.do === "click" && current?.page.score === gesture.click.score ? current.page : undefined;
      // Retain the small ordered measure headers and the active part from admission.
      const admitted: AdmittedWindow | null =
        admittedWindow && SHEET_WRITES.has(gesture.do)
          ? {
              session: admittedWindow.session,
              part: current?.page.score === admittedWindow ? (activePart(current.page)?.part ?? null) : null,
              measures: admittedWindow.measures,
              generation: this.#presentation,
            }
          : null;
      const moves = this.#lostMoves;
      const guardDraft = this.#guardsDraft();
      const click = gesture.do === "click" ? { placed: false } : null;
      const presentation = this.#presentation;
      const inputOwner = this.#inputOwner;
      const activation = this.#documents?.activationOf(this);
      if (click) this.#pendingClick = click;
      const anchor = this.#pendingClick;
      const number = ++this.#lastGesture;
      this.#queued += 1;
      if (this.#answer) this.#update({ waiting: this.#queued });
      void this.#enqueue(async () => {
        this.#queued -= 1;
        try {
          // A separately addressed bar does not depend on the refused placement.
          const followsRefusedRead =
            gesture.do === "goto" &&
            moves + 1 === this.#lostMoves &&
            this.#lastRefusedCaretRead === this.#lostMoves &&
            current?.page === this.#state?.page &&
            inputOwner === this.#inputOwner &&
            current?.typed === "" &&
            this.#state?.typed === "" &&
            !admittedWindow &&
            !stillPlaced &&
            !anchor &&
            !this.#pendingClick;
          if (
            this.#opening > 0 ||
            (moves !== this.#lostMoves && !followsRefusedRead) ||
            this.#project.status !== "ready" ||
            this.#documents?.activationOf(this) !== activation
          )
            return;
          if (this.#barOwnerRetired || this.#barSubmission?.uncertain || this.#techniqueSubmission) return;
          if (SHEET_WRITES.has(gesture.do) && this.#refuseBeatCommand()) return;
          if (!click && (number <= this.#lostTargetThrough || (anchor && !anchor.placed))) return;
          if (inputOwner !== this.#inputOwner && (click || (SHEET_WRITES.has(gesture.do) && !anchor?.placed))) return;
          const noteInputRevision = this.#state?.noteInputRevision;
          if (
            !anchor?.placed &&
            SHEET_WRITES.has(gesture.do) &&
            noteInputRevision !== undefined &&
            paintedRevision !== undefined &&
            !revisionAtLeast(paintedRevision, noteInputRevision)
          ) {
            return;
          }
          if (gesture.do === "dynamic") {
            // A palette choice belongs to the exact selection and revision that admitted it.
            const target = this.#state;
            if (
              !target ||
              target !== dynamicSource ||
              this.#barBlock(false) ||
              !matchesDynamic(target, gesture) ||
              !stillPlaced?.(target)
            ) {
              return;
            }
          }
          if (
            gesture.do === "tie" &&
            (this.#state !== gesture.basis ||
              this.#barBlock(false) ||
              !matchesTie(gesture.basis, gesture) ||
              !stillPlaced?.(gesture.basis))
          ) {
            return;
          }
          if (
            gesture.do === "transition" &&
            (this.#state !== gesture.basis ||
              this.#documents?.activationOf(this) !== transitionActivation ||
              this.#barBlock(false) ||
              !matchesTransition(gesture.basis, gesture) ||
              !stillPlaced?.(gesture.basis))
          ) {
            return;
          }
          if (isTechnique(gesture)) {
            const target = this.#state;
            if (
              !techniqueSource ||
              !target ||
              !sameAuthority(techniqueSource.page.score, target.page.score) ||
              techniqueSource.page.staff !== target.page.staff ||
              techniqueSource.page.voice !== target.page.voice ||
              techniqueSource.view !== target.view ||
              (tabTechnique && this.#documents?.activationOf(this) !== techniqueActivation) ||
              (localTechnique && (target !== techniqueSource || !!this.#follow.snapshot()?.page)) ||
              this.#barBlock(false) ||
              !matchesTechnique(target, gesture) ||
              !stillPlaced?.(target)
            ) {
              return;
            }
            if (localTechnique) {
              await this.#submitTechnique(gesture, target, inputOwner, techniqueActivation);
              return;
            }
          }
          if (gesture.do === "click" && presentation !== this.#presentation) {
            const instrument = partForStaff(gesture.click.score, gesture.click.staff)?.instrument;
            if (instrument?.kind === "fretted" && instrument.electricGuitar) return;
          }
          const placed = await this.#perform(gesture, seen, number, erasingRange, admitted, paintedPage, guardDraft);
          if (click && placed === true) {
            click.placed = true;
            this.#lostTargetThrough = 0;
          }
        } finally {
          if (click && this.#pendingClick === click) this.#pendingClick = null;
        }
      }).catch(() => {});
    }
    return this.idle();
  }

  /** Resolves when every gesture so far has been answered, or when a question waits for the musician. */
  idle(): Promise<void> {
    return new Promise((resolve) => {
      const end = () => {
        stop();
        resolve();
      };
      const stop = this.subscribe(() => {
        if (this.#answer) end();
      });
      void this.#queue.then(end);
      if (this.#answer) end();
    });
  }

  #enqueue(work: () => Promise<void>, showProblem = true): Promise<void> {
    const wasIdle = this.#pending === 0;
    this.#pending += 1;
    this.#suspendBlockedFollow();
    const done = this.#queue.then(work).finally(() => {
      this.#pending -= 1;
      if (this.#pending === 0) this.#notifyInputAvailability();
    });
    this.#queue = done.catch((error: unknown) => {
      if (!showProblem) return;
      if (error instanceof CallError && error.reason === "projectUncertain") this.#projectUncertain(error.message);
      else if (this.#state) this.#update({ problem: { kind: "refused", message: messageOf(error) } });
    });
    if (wasIdle) this.#notifyInputAvailability();
    return done;
  }

  #notifyInputAvailability(): void {
    for (const listener of this.#queueAvailabilityListeners) listener();
  }

  // Questions to the musician.

  /** Stops the queue until the musician decides. */
  #ask(question: Question): Promise<number | null> {
    if (this.#opening > 0) return Promise.resolve(null);
    return new Promise((resolve) => {
      this.#answer = (choice) => {
        this.#answer = null;
        if (choice === null) this.#protectWaitingUndo();
        this.#update({ problem: null, waiting: 0 });
        resolve(choice);
      };
      this.#update({ problem: question, waiting: this.#queued });
    });
  }

  /** Uses a gesture for the open question. Returns false if it means something else. */
  #decide(gesture: Gesture): boolean {
    const problem = this.#state?.problem;
    if (!this.#answer || !problem || problem.kind === "refused") return false;
    const count = problem.kind === "choose" ? problem.choices.length : 1;
    const picked = problem.kind === "choose" ? problem.picked : 0;
    // Undo gives up the step in question instead of the one before it.
    if (gesture.do === "cancel" || gesture.do === "undo") this.#answer(null);
    else if (gesture.do === "confirm") this.#answer(picked);
    else if (gesture.do === "choose" && gesture.index < count) this.#answer(gesture.index);
    else if (gesture.do === "line" && problem.kind === "choose") {
      this.#update({ problem: { ...problem, picked: (picked - gesture.by + count) % count } });
    } else return false;
    return true;
  }

  #set(state: EditorState, replaced = false): void {
    const previousPage = this.#state?.page;
    const previous = previousPage?.score;
    let next = state.page.score;
    const newSession = replaced || previous?.session !== next.session;
    const neckChanged =
      !!previousPage && previousPage !== state.page && changedActiveFrettedNeck(previousPage, state.page);
    const slotChanged = previousPage?.staff !== state.page.staff || previousPage?.voice !== state.page.voice;
    const topologyChanged = !!previous && previous.parts !== next.parts && orderedSlotsChanged(previous, next);
    if (newSession || previous?.revision !== next.revision || slotChanged) this.cancelBeatExtension();
    if (newSession || slotChanged || neckChanged || topologyChanged) {
      this.#inputOwner = Symbol();
      // A staff or voice-only read can keep the same music at the same revision.
      // It still needs a distinct drawing identity when the artist returns to it.
      if (previous === next) {
        next = { ...next };
        state = { ...state, page: { ...state.page, score: next } };
      }
      if (previousPage?.voice !== state.page.voice) {
        const range = state.range?.kind === "bars" ? state.range : null;
        state = { ...state, range, barDecision: null, barNotice: null };
      }
    }
    this.#paintedOwners.set(next, this.#inputOwner);
    if (newSession) this.#neckRevision = null;
    else if (neckChanged) {
      this.#neckRevision = next.revision;
      state = { ...state, noteInputRevision: next.revision };
    }
    if (previous?.session !== next.session || previous.revision !== next.revision) {
      this.#invalidateList();
      this.stopPlayback();
      const range =
        !newSession && state.range?.kind === "beats" && sameAuthority(state.range, next) ? state.range : null;
      state = { ...state, range, barDecision: null, barNotice: null };
      this.#barConfirmation = null;
      this.#passageConfirmation = null;
    } else if (
      this.#barConfirmation &&
      (!sameBarTarget(state, this.#barConfirmation.target) ||
        (state.page.clipboard?.token ?? null) !== this.#barConfirmation.clipboard)
    ) {
      state = { ...state, barDecision: null };
      this.#barConfirmation = null;
    }
    if (this.#passageConfirmation && !samePassagePlacement(state, this.#passageConfirmation.target.source)) {
      state = { ...state, barDecision: null };
      this.#passageConfirmation = null;
    }
    // Returning to the same part and bars starts a new presentation.
    if (
      !previousPage ||
      (previousPage !== state.page &&
        (previousPage.score.session !== next.session ||
          previousPage.voice !== state.page.voice ||
          neckChanged ||
          topologyChanged ||
          activePart(previousPage)?.part !== activePart(state.page)?.part ||
          !sameMeasureWindow(previousPage.score.measures, next.measures)))
    ) {
      this.#presentation = Symbol();
    }
    this.#state = state;
    this.#publishedState = state;
    if (newSession || previous?.parts !== next.parts) this.#trackPreviews.sync(next.parts, newSession);
    if (previous !== next) this.#overview.refresh();
    if (!state.typed) this.#previewDraft = false;
    this.#suspendBlockedFollow();
    if (previousPage !== state.page) this.#updateFollow();
    for (const listener of this.#listeners) listener();
  }

  #update(change: Partial<EditorState>): void {
    this.#set({ ...this.#now(), ...change });
  }

  #now(): EditorState {
    if (!this.#state) throw new Error("no score is open");
    return this.#state;
  }

  /** `seen` is what the window said when the key was pressed. Anything newer stays, because nobody has read it. */
  async #perform(
    gesture: Gesture,
    seen: Problem | null,
    number: number,
    erasingRange: BarTarget | null,
    admitted: AdmittedWindow | null,
    paintedPage: Page | undefined,
    guardDraft: boolean,
  ) {
    const state = this.#state;
    if (!state) return;
    const { page, problem } = state;
    if (
      admitted &&
      !(erasingRange && !state.typed) &&
      (admitted.generation !== this.#presentation || !matchesAdmittedWindow(admitted, page))
    ) {
      this.#protectWaitingUndo();
      if (!problem || problem === seen) {
        this.#update({
          problem: { kind: "refused", message: "The sheet changed before the edit. Try again on the current score." },
        });
      }
      return;
    }
    if (gesture.do === "click") {
      const { score, staff } = gesture.click;
      // The visible part can have several staves. A click from a different part
      // was aimed at a sheet that is no longer active.
      const paintedPart = partForStaff(score, staff);
      const currentPart = activePart(page);
      if (score.session !== page.score.session || paintedPart?.part !== currentPart?.part) return;
      const { note, measure } = gesture.click;
      const instrument = paintedPart?.instrument;
      if (note !== null) {
        const voice = voiceForStaff(page.score, staff, page.voice);
        const slots = barIn(score, staff, measure)?.voices ?? [];
        const hasHead = ({ cells }: (typeof slots)[number]) => cells.some((cell) => hasTarget(cell, note, null));
        const activeHead = slots.some((slot) => slot.voice === voice && hasHead(slot));
        if (!activeHead && (instrument?.kind === "fretted" || slots.some(hasHead))) return;
      }
      if (
        instrument?.kind === "fretted" &&
        instrument.electricGuitar &&
        (frettedNeckChanged(instrument, currentPart?.instrument) ||
          !sameMeasureWindow(score.measures, page.score.measures) ||
          (this.#neckRevision !== null && !revisionAtLeast(score.revision, this.#neckRevision)))
      )
        return;
      if (
        state.noteInputRevision !== undefined &&
        !revisionAtLeast(score.revision, state.noteInputRevision) &&
        (state.typed || !retainsClickAnchor(gesture.click, paintedPage, page))
      ) {
        return;
      }
    }
    if (!problem || problem !== seen) return this.#act(gesture, number, erasingRange, guardDraft);
    // The message goes together with what the gesture does. The window would show the old caret in between.
    this.#state = { ...state, problem: null };
    return this.#act(gesture, number, erasingRange, guardDraft).finally(() => this.#update({}));
  }

  async #act(gesture: Gesture, number: number, erasingRange: BarTarget | null, guardDraft: boolean) {
    const before = this.#now();
    const { typed, page } = before;
    if (gesture.do === "digit") {
      if (typed && !this.#canEnterDraft(before, guardDraft)) return;
      return this.#digit(gesture.digit, guardDraft);
    }
    if (gesture.do === "undo" && this.#waitingUndo && number <= this.#waitingUndo.through) {
      const expected = this.#waitingUndo.operation;
      if (!expected || expected !== page.lastOperation) return;
    }
    if (gesture.do === "cancel") {
      if (typed) return this.#update({ typed: "" });
      if (this.#barConfirmation || this.#passageConfirmation) return this.#cancelBarDecision();
      return this.clearRange();
    }
    if (typed !== "") {
      if (gesture.do === "eraseDigit") return this.#update({ typed: typed.slice(0, -1) });
      if (gesture.do === "undo" || gesture.do === "redo") {
        // The digit is the last step, so Undo takes back only that. To enter it would end Redo.
        this.#update({ typed: "" });
        if (gesture.do === "undo") return;
      } else {
        // Every other key first enters the digits that are waiting. During preview,
        // the queued command needs the old fret target to still be on screen.
        if (!this.#canEnterDraft(before, guardDraft)) return;
        await this.#enterFret(Number(typed));
        if (gesture.do === "confirm" || this.#opening > 0) return;
        if (gesture.do !== "click" && number <= this.#lostTargetThrough) return;
      }
    }
    switch (gesture.do) {
      case "time":
        return this.#moveInTime(gesture.by);
      case "bar":
        return this.#moveToBar(currentStop(this.#now()).number + gesture.by, "first");
      case "edge":
        return this.#moveToBar(currentStop(this.#now()).number, gesture.to);
      case "goto":
        return this.#moveToBar(Math.min(Math.max(1, gesture.bar), page.score.measureCount), "first");
      case "line":
        return this.#moveLine(gesture.by);
      case "view":
        return this.#changeView(gesture.view);
      case "click":
        return this.#click(gesture.click);
      case "confirm":
        return this.#writePlace("change");
      case "addTone":
        return this.#writePlace("add");
      case "setLetRing":
      case "setPalmMute":
      case "setArticulation":
        await this.#submit({ do: "edit", edits: [gesture] });
        return;
      case "dynamic":
      case "tie":
        await this.#submit({ do: "edit", edits: [gesture.edit] });
        return;
      case "transition":
        // Once sent, the edit owns the tab through its receipt or recovery.
        this.#transitionSubmitting = true;
        try {
          await this.#submit({ do: "edit", edits: [gesture.edit] });
        } finally {
          this.#transitionSubmitting = false;
        }
        return;
      case "vibrato":
      case "tremoloBarVibrato":
        this.#vibratoSubmitting = true;
        try {
          await this.#submit({
            do: "edit",
            edits: [
              gesture.do === "vibrato"
                ? { do: "setVibrato", note: gesture.note, vibrato: gesture.vibrato }
                : { do: "setTremoloBarVibrato", event: gesture.event, vibrato: gesture.vibrato },
            ],
          });
        } finally {
          this.#vibratoSubmitting = false;
        }
        return;
      case "letter":
        return this.#letter(gesture.letter);
      case "semitone":
        return this.#semitone(gesture.by);
      case "string":
        return this.#otherString(gesture.by);
      case "base":
        return this.#setValue({ base: gesture.base, dots: 0, tuplet: null });
      case "length": {
        const value = currentValue(this.#now());
        const base = BASES[BASES.indexOf(value.base) - gesture.by];
        return base ? this.#setValue({ ...value, base }) : undefined;
      }
      case "dot": {
        const value = currentValue(this.#now());
        const dots = gesture.dots ?? 1;
        return this.#setValue({ ...value, dots: value.dots === dots ? 0 : dots });
      }
      case "triplet": {
        const value = currentValue(this.#now());
        const triplet = isTriplet(value);
        // A gesture queued at an earlier caret can reach a different written ratio.
        if (value.tuplet && !triplet) return;
        return this.#setValue({ ...value, tuplet: triplet ? null : TRIPLET });
      }
      case "rest":
        return this.#rest();
      case "delete":
      case "eraseDigit":
        if (erasingRange) {
          const state = this.#now();
          if (!sameBarTarget(state, erasingRange)) return this.#barRefusal("clear", STALE_BARS);
          if (state.barDecision) return this.#barRefusal("clear", "Finish or cancel the current bar confirmation.");
          await this.#sendBars("clear", erasingRange, null);
          return;
        }
        // A selection may have been established by an earlier queued gesture.
        if (this.#now().range) return this.#barRefusal("clear", "Use Clear contents on the current bar selection.");
        return this.#delete();
      case "undo":
        await this.#submit({ do: "undo" });
        return;
      case "redo":
        await this.#submit({ do: "redo" });
        return;
    }
  }

  #beatSelectionReady(source: ScoreWindow | undefined): boolean {
    const state = this.#state;
    if (!state || this.#barOwnerRetired || (source && source !== state.page.score)) return false;
    const message =
      this.#barBlock(false) ??
      this.#inputBlock("selecting beats") ??
      (this.#sectionReading ? "Wait for the current section action to finish." : null) ??
      (state.barDecision ? "Finish or cancel the current bar confirmation." : null) ??
      (state.problem && state.problem.kind !== "refused" ? "Resolve the current score question first." : null) ??
      (this.#follow.snapshot()?.page ? "Return to editing to select beats." : null);
    if (message) this.#barNotice(message);
    return message === null;
  }

  #extendBeats(by: -1 | 1, source?: ScoreWindow): Promise<void> {
    if (!this.#beatSelectionReady(source)) return Promise.resolve();
    const before = this.#now();
    const { page } = before;
    const previous = before.range?.kind === "beats" ? before.range : beatRange(page, before.caret, before.caret);
    if (!previous || selectedBeats(page, previous).length === 0) {
      this.#barNotice("Place the caret on a written note or rest to select beats.");
      return Promise.resolve();
    }
    const focus = beatIndex(page, previous.focus);
    if (page.stops[focus + by]) {
      const range = beatRange(page, before.caret, focus + by);
      if (range) this.#update({ range, barNotice: null });
      else this.#barNotice(BEAT_BOUNDARY);
      return Promise.resolve();
    }

    const number = previous.focus.bar.number + by;
    if (number < 1 || number > page.score.measureCount) {
      this.#barNotice(BEAT_BOUNDARY);
      return Promise.resolve();
    }
    if (Math.abs(number - previous.anchor.bar.number) >= WINDOW) {
      this.#barNotice(`Select beats across up to ${WINDOW} bars.`);
      return Promise.resolve();
    }

    const pending = { cancelled: false };
    const presentation = this.#presentation;
    const interrupted = () => {
      const live = this.#state;
      return (
        pending.cancelled ||
        this.#barOwnerRetired ||
        this.#presentation !== presentation ||
        live?.page !== page ||
        live.range !== before.range ||
        live.caret !== before.caret ||
        live.selected !== before.selected ||
        live.view !== before.view ||
        !!this.#follow.snapshot()?.page
      );
    };
    const { bar, onset } = previous.anchor;
    const first = by === 1 ? number - WINDOW + 1 : number;
    const request = { ...this.#request({ measure: bar.measure, onset }), first };
    this.#beatRead = pending;
    return this.#enqueue(async () => {
      try {
        if (interrupted()) return;
        const next = await this.#readOverviewPage(before, request, bar, [], interrupted);
        if (!next || interrupted()) return;
        const nextAnchor = beatIndex(next, previous.anchor);
        const nextFocus = beatIndex(next, previous.focus);
        const adjacent = next.stops[nextFocus + by];
        const range =
          nextAnchor === next.caret && nextFocus >= 0 && adjacent?.number === number
            ? beatRange(next, nextAnchor, nextFocus + by)
            : null;
        if (!range) return this.#barNotice(adjacent?.event ? STALE_BEATS : BEAT_BOUNDARY);
        this.#show(next, nextAnchor, { range, barDecision: null, barNotice: null });
      } catch {
        if (!interrupted()) this.#barNotice(STALE_BEATS);
      } finally {
        this.#beatRead = null;
        this.#notifyInputAvailability();
      }
    }, false);
  }

  /** Select a drag on one verified drawing, keeping its starting tone as the caret. */
  selectBeats(anchor: Click, focus: Click): void {
    if (!this.#beatSelectionReady(anchor.score)) return;
    const before = this.#now();
    const { page } = before;
    const indexOf = (hit: Click) => {
      if (hit.score !== page.score || hit.staff !== page.staff || hit.inside !== null) return -1;
      const index = page.stops.findIndex(({ measure, onset }) => measure === hit.measure && onset === hit.onset);
      const beat = writtenBeat(page, index);
      if (!beat || (hit.note === null ? beat.cell.kind !== "rest" : !hasTarget(beat.cell, hit.note, null))) return -1;
      return index;
    };
    const start = indexOf(anchor);
    const range = beatRange(page, start, indexOf(focus));
    if (!range) {
      this.#barNotice(BEAT_BOUNDARY);
      return;
    }
    this.#placeClick(before, anchor, start, range);
  }

  /** Selects Paste routing. During a beat transfer the route stays on beats, but Paste is disabled. */
  hasPassageClipboard = (): boolean => this.#clipboard.prefersBeats;

  /** A mounted control must also check its live drawing before invoking passage. */
  canPassage = (command: PassageCommand): boolean => {
    const state = this.#state;
    if (!state || this.#passageBlock(command)) return false;
    const target = passageTarget(state, command, this.#clipboard.beats, this.#clipboard.previous);
    return target !== null && typeof target !== "string";
  };

  /** Binds the command to the initiating score, caret or range, and optional mounted drawing gate. */
  passage(
    command: PassageCommand,
    stillPlaced?: (state: EditorState) => boolean,
    onRetryReady?: () => void,
  ): Promise<void> {
    const state = this.#state;
    if (!state) return Promise.resolve();
    const blocked = this.#passageBlock(command);
    if (blocked) return Promise.resolve(this.#barNotice(blocked));
    const target = passageTarget(state, command, this.#clipboard.beats, this.#clipboard.previous, stillPlaced);
    if (typeof target === "string") return Promise.resolve(this.#barNotice(target));
    if (!target || (stillPlaced && !stillPlaced(state))) {
      const message = target ? STALE_BEATS : "Choose written beats in the active staff and voice for this action.";
      return Promise.resolve(this.#barNotice(message));
    }
    const transfer =
      command === "copy" || command === "cut" ? ({ kind: "beats", owner: this.#clipboardOwner } as const) : null;
    return this.#enqueuePassage(target, transfer, onRetryReady);
  }

  #passageBlock(command: PassageCommand, ownWork = false, transfer: ClipboardTransfer | null = null): string | null {
    const state = this.#now();
    const pending = this.#clipboard.pending;
    return (
      this.#barBlock(false, ownWork) ??
      this.#inputBlock("editing beats", false, ownWork ? 1 : 0) ??
      (this.#documentClose ? "Check the pending Close result first." : null) ??
      (this.#beatRead ? BEAT_PENDING : null) ??
      (this.#sectionReading ? "Wait for the current section action to finish." : null) ??
      (state.barDecision ? "Finish or cancel the current score confirmation." : null) ??
      (state.problem && state.problem.kind !== "refused" ? "Resolve the current score question first." : null) ??
      (this.#follow.snapshot()?.page ? "Return to editing to edit beats." : null) ??
      (state.range?.kind === "bars" ? "Use the whole-bar commands for a bar selection." : null) ??
      (pending && pending !== transfer && (command === "copy" || command === "cut" || command === "paste")
        ? CLIPBOARD_PENDING
        : null) ??
      (command === "paste" && (!this.hasPassageClipboard() || !this.#clipboard.beats)
        ? "Copy or Cut beats before pasting."
        : null)
    );
  }

  #passageStillPlaced(target: PassageTarget): boolean {
    const state = this.#now();
    return samePassagePlacement(state, target.source) && (!target.stillPlaced || target.stillPlaced(state));
  }

  #enqueuePassage(target: PassageTarget, transfer: ClipboardTransfer | null, onRetryReady?: () => void): Promise<void> {
    this.#passageQueued = true;
    if (transfer && !this.#clipboard.begin(transfer)) {
      this.#passageQueued = false;
      return Promise.resolve(this.#barNotice(CLIPBOARD_PENDING));
    }
    return this.#enqueue(async () => {
      try {
        const { passage } = target;
        const blocked = this.#passageBlock(
          passage.command === "technique" ? passage.technique : passage.command,
          true,
          transfer,
        );
        if (blocked) return this.#barNotice(blocked);
        if (!this.#passageStillPlaced(target)) return this.#barNotice(STALE_BEATS);
        const token = this.#clipboard.beats?.token ?? null;
        if (
          ("previous" in passage && passage.previous !== this.#clipboard.previous) ||
          ("clipboard" in passage && passage.clipboard !== token)
        ) {
          return this.#barNotice(CLIPBOARD_CHANGED);
        }
        const { session, revision } = target.source.page.score;
        const { bar, onset } = target.landing;
        const submission: PassageSubmission = {
          target,
          intent: { session, expected: revision, operation: newOperation(), action: { do: "beats", passage } },
          request: this.#request({ measure: bar.measure, onset }),
          transfer,
          pending: 0,
          attempts: 0,
          waiting: false,
          answer: null,
        };
        this.#passageSubmission = submission;
        await this.#deliverPassage(submission);
        if (this.#passageSubmission === submission && submission.pending < MAX_PENDING_BAR_ATTEMPTS) {
          onRetryReady?.();
        }
      } finally {
        this.#passageQueued = false;
        if (transfer && this.#passageSubmission?.transfer !== transfer) this.#clipboard.finish(transfer);
      }
    });
  }

  #resolvePassage(accept: boolean, decision: BarDecision, onRetryReady?: () => void): Promise<void> {
    const confirmation = this.#passageConfirmation;
    if (!confirmation || confirmation.decision !== decision) return Promise.resolve();
    this.#cancelBarDecision();
    if (!accept) return Promise.resolve();
    const { target } = confirmation;
    const blocked = this.#passageBlock("paste");
    if (blocked) return Promise.resolve(this.#barNotice(blocked));
    if (!this.#passageStillPlaced(target)) return Promise.resolve(this.#barNotice(STALE_BEATS));
    if (target.passage.clipboard !== this.#clipboard.beats?.token) {
      return Promise.resolve(this.#barNotice(CLIPBOARD_CHANGED));
    }
    return this.#enqueuePassage({ ...target, passage: { ...target.passage, replace: true } }, null, onRetryReady);
  }

  #retryPassage(): Promise<void> {
    const submission = this.#passageSubmission;
    if (!submission || this.#pending) return Promise.resolve();
    return this.#enqueue(() => this.#deliverPassage(submission));
  }

  async #deliverPassage(submission: PassageSubmission): Promise<void> {
    if (this.#passageSubmission !== submission) return;
    if (this.#takePassageAnswer(submission)) return;
    if (submission.pending < MAX_PENDING_BAR_ATTEMPTS) {
      const { intent, request } = submission;
      submission.waiting = true;
      if (submission.attempts) this.#barNotice(PASSAGE_WAITING);
      await withinProjectWait(async () => {
        submission.pending += 1;
        submission.attempts += 1;
        try {
          const answer = await this.#port.submit(intent, request);
          if (this.#passageSubmission === submission && verifiedPassageAnswer(submission, answer)) {
            // A receipt beats a refusal from an overlapping attempt. Late replies only supply evidence.
            const previous = submission.answer;
            if (
              !(previous instanceof CallError) &&
              (answer.reply.result === "done" ||
                (previous?.reply.result !== "done" &&
                  (answer.reply.result === "stale" || previous?.reply.result !== "stale")))
            )
              submission.answer = answer;
          }
        } catch (error) {
          if (
            this.#passageSubmission === submission &&
            error instanceof CallError &&
            (error.reason === "projectUncertain" ||
              (!(submission.answer instanceof CallError && submission.answer.reason === "projectUncertain") &&
                (error.reason === "closedSession" || error.reason === "sessionUnavailable")) ||
              (!submission.answer && submission.attempts === 1 && PASSAGE_CALL_REFUSALS.has(error.reason)))
          )
            submission.answer = error;
        } finally {
          const wasSaturated = submission.pending >= MAX_PENDING_BAR_ATTEMPTS;
          submission.pending -= 1;
          // Finish after any current delivery has finished checking its own result.
          // A parked Copy still belongs to its original editor.
          if (this.#passageSubmission === submission && (wasSaturated || submission.answer)) {
            void this.#queue
              .then(() => {
                if (this.#passageSubmission !== submission || this.#takePassageAnswer(submission)) return;
                const message = passageWait(submission);
                if (this.#state?.barNotice !== message) this.#barNotice(message);
              })
              .catch(() => {});
          }
        }
      }, RETRY_PASSAGE).catch(() => undefined);
      submission.waiting = false;
      if (this.#takePassageAnswer(submission)) return;
    }
    this.#barNotice(passageWait(submission));
  }

  #takePassageAnswer(submission: PassageSubmission): boolean {
    const { answer, intent, target, transfer } = submission;
    if (!answer || this.#passageSubmission !== submission) return false;
    const before = this.#now();
    if (!sameAuthority(before.page.score, target.source.page.score)) return false;
    if (answer instanceof CallError) {
      const closed = answer.reason === "closedSession" || answer.reason === "sessionUnavailable";
      if (transfer && submission.attempts > 1) this.#clipboard.fenceBeatPaste();
      this.#finishPassage(submission);
      if (closed) this.#loseBarAuthority();
      else if (answer.reason === "projectUncertain") {
        this.#projectUncertain(answer.message);
        this.#barNotice(answer.message);
      } else this.#barNotice(answer.message);
      return true;
    }
    const { reply, page, beatClipboard } = answer;
    if (reply.result === "refused" && submission.pending > 0) return false;
    const passage = intent.action.passage;
    const newer = page.score.revision !== intent.expected;
    let range: BeatRange | null = null;
    if (reply.result === "done" && passage.command === "technique" && reply.revision === page.score.revision) {
      const original = target.source.range;
      range = original?.kind === "beats" ? { ...original, revision: reply.revision } : null;
    }
    const resolved =
      reply.result === "done" &&
      transfer &&
      beatClipboard?.token === `${intent.session}:${intent.operation}` &&
      beatClipboard.count === target.count
        ? beatClipboard
        : undefined;
    if (!newer && !repeatWindowsAgree(before.page.score, page.score)) return false;
    if (newer && !this.#show(page, page.caret, { range })) return false;
    if (newer) this.#select(passage.command === "technique" || passage.command === "copy" ? before.selected : null);
    if (reply.result === "refused" && reply.refusal.reason === "beatClipboardChanged") {
      if ("previous" in passage) this.#clipboard.observe(passage.previous, beatClipboard ?? null);
      if ("clipboard" in passage) this.#clipboard.observe(passage.clipboard, beatClipboard ?? null);
    } else if (reply.result === "done" && "previous" in passage && !resolved) {
      this.#clipboard.observe(passage.previous, beatClipboard ?? null);
      this.#clipboard.fenceBeatPaste();
    }
    this.#finishPassage(submission, resolved);

    if (reply.result === "stale") this.#barNotice(STALE_BEATS);
    else if (reply.result === "refused") {
      if (
        passage.command === "paste" &&
        !passage.replace &&
        reply.refusal.reason === "beatReplacementRequired" &&
        beatClipboard?.token === passage.clipboard &&
        this.#clipboard.beats?.token === passage.clipboard &&
        !this.#clipboard.pending &&
        this.hasPassageClipboard() &&
        this.#passageStillPlaced(target)
      ) {
        const decision = Object.freeze({
          command: "pasteBeats",
          message: "Replace the notes and rests covered by this passage in the current voice?",
        } as const);
        this.#passageConfirmation = { decision, target: { ...target, passage } };
        this.#update({ barDecision: decision, barNotice: null });
      } else {
        this.#barNotice(reply.refusal.message);
      }
    } else if (transfer) {
      this.#barNotice(
        resolved
          ? `${passage.command === "copy" ? "Copied" : "Cut"} ${target.count} ${target.count === 1 ? "beat" : "beats"}.`
          : "The beat transfer finished, but its clipboard token is no longer current.",
      );
    } else {
      this.#update({ barNotice: null });
    }
    return true;
  }

  #finishPassage(submission: PassageSubmission, installed?: BeatClipboard): void {
    this.#waitingUndo = null;
    this.#passageSubmission = null;
    if (submission.transfer) this.#clipboard.finish(submission.transfer, installed);
  }

  // Whole written bars. Local selections hold only names from Rust pages.

  selectBars(anchor: BarPoint, focus: BarPoint, source: ScoreWindow): Promise<void> {
    if (source === this.#state?.page.score) this.cancelBeatExtension();
    return this.#enqueueBars(async () => {
      const state = this.#now();
      const range = state.range?.kind === "bars" ? state.range : null;
      if (
        source !== state.page.score ||
        !listedBar(source, focus) ||
        !(listedBar(source, anchor) || sameBar(range?.anchor, anchor) || sameBar(range?.focus, anchor))
      ) {
        return this.#barNotice(STALE_BARS);
      }
      this.#setRange(anchor, focus);
    });
  }

  clearRange(): void {
    if (this.#scoreExport.state()) return;
    this.cancelBeatExtension();
    if (this.#barSubmission?.uncertain || this.#passageQueued || this.#passageSubmission) return;
    if (this.#state?.range || this.#state?.barNotice || this.#state?.barDecision) {
      this.#barConfirmation = null;
      this.#passageConfirmation = null;
      this.#update({ range: null, barNotice: null, barDecision: null });
    }
  }

  /** Activates the clicked track and its first stop in that bar. */
  goToMeasure(point: BarPoint, source: ScoreWindow, staff?: Name): Promise<boolean> {
    return this.#enqueueNavigation(source, staff, { measure: point.measure, number: point.number });
  }

  /** Activates the track at the current musical position, preserving a whole-bar range. */
  selectTrack(staff: Name, source: ScoreWindow): Promise<boolean> {
    return this.#enqueueNavigation(source, staff);
  }

  /** Reads an existing slot at the same written position. Rust owns which slots exist. */
  async selectVoice(voice: number, source: EditorState): Promise<boolean> {
    if (source !== this.#state || !this.voiceAvailable() || !voiceNumbers(source).includes(voice)) return false;
    if (voice === source.page.voice) return true;
    const { page } = source;
    const point = currentStop(source);
    const request = { ...this.#request({ measure: point.measure, onset: point.onset }), voice };
    let selected = false;
    this.#voiceReading = true;
    await this.#enqueue(async () => {
      if (this.#state !== source || this.#dialogDraft || this.#guitarInputBlock("the active voice", true)) return;
      try {
        const reply = await withinProjectWait(
          () => this.#port.read(page.score.session, request),
          "No score page came.",
        );
        if (
          this.#state !== source ||
          this.#dialogDraft ||
          this.#guitarInputBlock("the active voice", true) ||
          !navigationPage(reply, page, page.staff, voice, point, point.onset, request.step)
        )
          return;
        // Metadata and both clipboards belong to the existing session, including changes made without a revision.
        selected = this.#show({ ...page, voice: reply.voice, stops: reply.stops, caret: reply.caret });
        if (selected) this.#select();
      } catch (error) {
        if (this.#state === source) this.#dialogEditAuthorityError(error);
      }
    }, false).finally(() => {
      this.#voiceReading = false;
      this.#notifyInputAvailability();
    });
    return selected;
  }

  /** Places the caret at the first stop of the adjacent written marker on the current staff. */
  jumpSection(source: EditorState, direction: SectionDirection): Promise<boolean> {
    return this.#withSectionRead(source, async (current) => {
      const { score, staff } = source.page;
      const limit = direction === 1 ? score.measureCount : 1;
      for await (const { bars, summary } of this.#sectionWindows(score, currentStop(source).number, limit, current)) {
        if (!current()) return false;
        const marker = bars.find(({ section }) => section !== undefined);
        if (!marker) continue;
        const moved = summary
          ? await this.#navigateOverview(source, staff, marker, summary, () => !current())
          : await this.#navigate(source, staff, marker, () => !current(), false);
        if (moved) this.#lostTargetThrough = 0;
        return moved;
      }
      return false;
    });
  }

  /** Selects a written section without moving the caret or showing another page. */
  selectSection(point: OverviewMeasure, score: ScoreWindow): Promise<boolean> {
    const source = this.#state;
    const anchor = score.measures.find((bar) => sameBar(bar, point));
    if (!source || source.page.score !== score || anchor?.section === undefined || anchor.section !== point.section) {
      return Promise.resolve(false);
    }
    return this.#withSectionRead(source, async (current) => {
      const limit = Math.min(score.measureCount, anchor.number + MAX_BAR_RANGE);
      let focus: BarPoint = anchor;
      let through = anchor.number;
      const summaries: Overview[] = [];
      scan: for await (const { bars, summary } of this.#sectionWindows(score, anchor.number, limit, current)) {
        if (!current()) return false;
        if (summary) summaries.push(summary);
        for (const bar of bars) {
          through = bar.number;
          if (bar.section !== undefined) break scan;
          focus = bar;
        }
      }
      if (!current()) return false;
      if (summaries.length && !(await this.#verifySectionPages(source, summaries, through, current))) return false;
      if (!current()) return false;
      if (focus.number - anchor.number >= MAX_BAR_RANGE) {
        this.#barNotice(`Select up to ${MAX_BAR_RANGE} bars.`);
        return false;
      }
      this.#setRange(anchor, focus);
      return true;
    });
  }

  /** Check every offscreen bar through the claimed boundary, including the terminating marker. */
  async #verifySectionPages(
    source: EditorState,
    summaries: readonly Overview[],
    through: number,
    current: () => boolean,
  ): Promise<boolean> {
    const bars = summaries.flatMap(({ measures }) => measures.filter(({ number }) => number <= through));
    for (let offset = 0; offset < bars.length; offset += WINDOW) {
      const point = bars[offset];
      if (!point || !current()) return false;
      const request = {
        ...this.#request({ number: point.number, onset: "first" }),
        first: point.number,
        count: Math.min(WINDOW, bars.length - offset),
      };
      const checked = await this.#readOverviewPage(source, request, point, summaries, () => !current());
      if (!checked || !current()) return false;
    }
    return true;
  }

  async #withSectionRead(source: EditorState, work: (current: () => boolean) => Promise<boolean>): Promise<boolean> {
    const current = () =>
      this.#state === source &&
      !source.barDecision &&
      (!source.problem || source.problem.kind === "refused") &&
      !this.#inputBlock("using a section") &&
      !this.#barBlock(false);
    if (this.#sectionReading || !current()) return false;
    this.#sectionReading = true;
    try {
      return await work(current);
    } catch {
      if (current()) this.#barNotice(STALE_BARS);
      return false;
    } finally {
      this.#sectionReading = false;
    }
  }

  #sectionWindows(score: ScoreWindow, origin: number, limit: number, current: () => boolean) {
    return writtenBarWindows(score, origin, limit, async (call) => {
      if (!current()) return null;
      const reply = await requestOverview(this.#port, call);
      if (!current()) return null;
      const summary = verifiedOverview(reply, call, score);
      if (!summary) throw new Error(STALE_BARS);
      return summary;
    });
  }

  #enqueueNavigation(source: ScoreWindow, staff?: Name, bar?: BarPoint): Promise<boolean> {
    if (
      this.#scoreExport.state() ||
      this.#voiceReading ||
      (this.#dialogDraft && locksDialogPlacement(this.#dialogDraft.basis))
    )
      return Promise.resolve(false);
    const page = this.#state?.page;
    if (!page) return Promise.resolve(false);
    if (source === page.score) this.cancelBeatExtension();
    const target = staff ?? page.staff;
    const move = { placed: false };
    this.#pendingClick = move;
    const moves = this.#lostMoves;
    const guardDraft = this.#guardsDraft();
    const offPage = bar && !listedBar(source, bar) ? bar : null;
    const summary = offPage ? this.#overview.target(source, target, offPage) : null;
    const blocked = this.#barBlock(offPage === null);
    const valid = source === page.score && (!offPage || summary) && partForStaff(source, target);
    if (blocked || !valid) this.#barNotice(blocked ?? STALE_BARS);

    return new Promise((resolve) => {
      let interrupted = false;
      const finish = (placed: boolean) => {
        stop();
        resolve(placed);
      };
      const checkQuestion = () => {
        if (this.#answer) {
          interrupted = true;
          finish(false);
        }
      };
      const stop = this.subscribe(checkQuestion);
      const done = this.#enqueue(async () => {
        try {
          if (blocked || !valid || interrupted || this.#barOwnerRetired || this.#barSubmission?.uncertain) return;
          const waiting = this.#barBlock(offPage === null);
          const before = this.#now();
          if (
            waiting ||
            moves !== this.#lostMoves ||
            !sameAuthority(source, before.page.score) ||
            (offPage && (source !== before.page.score || this.#overview.target(source, target, offPage) !== summary))
          ) {
            this.#barNotice(waiting ?? STALE_BARS);
            return;
          }
          move.placed =
            offPage && summary
              ? await this.#navigateOverview(
                  before,
                  target,
                  offPage,
                  summary,
                  () => interrupted || this.#overview.target(source, target, offPage) !== summary,
                )
              : await this.#navigate(before, target, bar, () => interrupted, guardDraft);
          if (move.placed) this.#lostTargetThrough = 0;
        } finally {
          if (this.#pendingClick === move) this.#pendingClick = null;
        }
      });
      void done.then(
        () => finish(move.placed),
        () => finish(false),
      );
      if (blocked || !valid) finish(false);
      else checkQuestion();
    });
  }

  async #navigateOverview(
    before: EditorState,
    staff: Name,
    point: BarPoint,
    summary: Overview,
    interrupted: () => boolean,
  ): Promise<boolean> {
    const wanted = this.#request({ number: point.number, onset: "first" }, point.number);
    const first = Math.min(wanted.first, Math.max(1, before.page.score.measureCount - wanted.count + 1));
    const request = { ...wanted, first, staff, voice: voiceForStaff(before.page.score, staff, wanted.voice) };
    const next = await this.#readOverviewPage(before, request, point, [summary], interrupted);
    if (!next || interrupted() || this.#barBlock(false) || this.#now().page !== before.page) return false;
    this.#barConfirmation = null;
    if (!this.#show(next, next.caret, { range: null, barDecision: null, barNotice: null })) return false;
    this.#select();
    return true;
  }

  async #readOverviewPage(
    before: EditorState,
    request: PageRequest,
    point: BarPoint,
    summaries: readonly Overview[],
    interrupted: () => boolean,
  ): Promise<Page | null> {
    const { page } = before;
    const reply = await withinProjectWait(() => this.#port.read(page.score.session, request), "No score page came.");
    if (interrupted() || this.#barBlock(false) || this.#now().page !== page) return null;
    const onset = request.caret && "measure" in request.caret ? request.caret.onset : null;
    if (!overviewNavigationPage(reply, page, request, point, summaries, onset)) {
      this.#barNotice(onset === null ? STALE_BARS : STALE_BEATS);
      return null;
    }
    // Like a local track switch, a read cannot change project or history metadata.
    return {
      ...page,
      score: reply.score,
      staff: reply.staff,
      voice: reply.voice,
      stops: reply.stops,
      caret: reply.caret,
    };
  }

  async #navigate(
    before: EditorState,
    staff: Name,
    bar: BarPoint | undefined,
    interrupted: () => boolean,
    guardDraft: boolean,
  ): Promise<boolean> {
    const old = currentStop(before);
    const point = bar ?? old;
    const onset = bar ? null : old.onset;
    const switching = staff !== before.page.staff;
    if (!switching && !bar) return true;
    const first = (page: Page) => page.stops.findIndex((stop) => sameBar(stop, point));
    if (before.typed && (switching || (bar && first(before.page) !== before.caret))) {
      if (!this.#canEnterDraft(before, guardDraft)) return false;
      if (!(await this.#enterFret(Number(before.typed)))) return false;
    }

    const state = this.#now();
    const { score } = state.page;
    if (
      interrupted() ||
      this.#barBlock(true) ||
      score.session !== before.page.score.session ||
      state.page.staff !== before.page.staff ||
      state.page.voice !== before.page.voice
    ) {
      return false;
    }
    if (!listedBar(score, point)) {
      this.#barNotice(STALE_BARS);
      return false;
    }
    let page = state.page;
    let caret = bar ? first(page) : state.caret;
    if (switching) {
      const request = {
        ...this.#request(onset === null ? { number: point.number, onset: "first" } : { measure: point.measure, onset }),
        staff,
        voice: voiceForStaff(score, staff, page.voice),
      } as const;
      const reply = await withinProjectWait(() => this.#port.read(score.session, request), "No score page came.");
      if (interrupted() || this.#barBlock(true) || this.#now().page !== state.page) return false;
      if (!navigationPage(reply, page, staff, request.voice, point, onset, request.step)) {
        this.#barNotice(STALE_BARS);
        return false;
      }
      // Copy and Save can change metadata without advancing the score revision.
      // A checked navigation read grants authority only for the staff and stops.
      page = { ...page, staff: reply.staff, voice: reply.voice, stops: reply.stops, caret: reply.caret };
      caret = reply.caret;
    }
    if (caret < 0) {
      this.#barNotice(STALE_BARS);
      return false;
    }
    this.#barConfirmation = null;
    const currentRange = this.#now().range;
    const range = !bar && currentRange?.kind === "bars" ? currentRange : null;
    if (!this.#show(page, caret, { range, barDecision: null, barNotice: null })) {
      return false;
    }
    this.#select();
    return true;
  }

  #setRange(anchor: BarPoint, focus: BarPoint): void {
    if (Math.abs(focus.number - anchor.number) >= MAX_BAR_RANGE) {
      this.#barNotice(`Select up to ${MAX_BAR_RANGE} bars.`);
      return;
    }
    const point = ({ measure, number }: BarPoint): BarPoint => Object.freeze({ measure, number });
    this.#update({
      range: Object.freeze({ kind: "bars", anchor: point(anchor), focus: point(focus) }),
      barNotice: null,
    });
  }

  #extendBars(gesture: Extract<Gesture, { do: "extendBars" | "extendBarsTo" | "selectAllBars" }>): Promise<void> {
    return this.#enqueueBars(async () => {
      const before = this.#now();
      const { score } = before.page;
      const all = gesture.do === "selectAllBars";
      const range = before.range?.kind === "bars" ? before.range : null;
      const anchor = range?.anchor ?? currentStop(before);
      const first = all ? 1 : anchor.number;
      const edge = all || (gesture.do === "extendBarsTo" && gesture.to === "last") ? score.measureCount : 1;
      const end =
        gesture.do === "extendBars"
          ? Math.min(score.measureCount, Math.max(1, (range?.focus.number ?? anchor.number) + gesture.by))
          : edge;
      if (Math.abs(end - first) >= MAX_BAR_RANGE) return this.#barNotice(`Select up to ${MAX_BAR_RANGE} bars.`);

      const at = (number: number) => score.measures.find((measure) => measure.number === number);
      const firstPage = all && !at(first) ? await this.#numberedBar(before, first) : null;
      const start = all ? (at(first) ?? firstPage?.score.measures.find((measure) => measure.number === first)) : anchor;
      const lastPage = !at(end) ? await this.#numberedBar(before, end) : null;
      const focus = at(end) ?? lastPage?.score.measures.find((measure) => measure.number === end);
      if (!start || !focus || !sameAuthority(score, this.#now().page.score)) return this.#barNotice(STALE_BARS);
      if (lastPage) {
        this.#show(lastPage);
        this.#select();
      }
      this.#setRange(start, focus);
    });
  }

  async #numberedBar(state: EditorState, number: number): Promise<Page | null> {
    const { score } = state.page;
    const request = this.#request({ number, onset: "first" }, number);
    const page = await withinProjectWait(() => this.#port.read(score.session, request), "No score page came.").catch(
      () => null,
    );
    const stop = page?.stops[page.caret];
    return page &&
      stop?.number === number &&
      listedBar(page.score, stop) &&
      sameAuthority(score, page.score) &&
      validRepeatWindow(page.score) &&
      repeatWindowsAgree(score, page.score) &&
      validRepeatTransitions(page.score) &&
      page.staff === state.page.staff &&
      page.voice === state.page.voice
      ? page
      : null;
  }

  bars(
    command: BarCommand,
    insertion?: { readonly options: BarInsertion; readonly placed: (state: EditorState) => boolean },
  ): Promise<void> {
    const state = this.#state;
    if (!state) return Promise.resolve();
    if (this.#refuseBeatCommand()) return Promise.resolve();
    if (state.page.score.nonlinearForm) return Promise.resolve(this.#barRefusal(command, NONLINEAR_BARS));
    const target = barTarget(state);
    if (!target) return Promise.resolve();
    if (insertion && !insertion.placed(state)) return Promise.resolve(this.#barRefusal(command, STALE_BARS));
    const paste = command === "paste" || command === "pasteInsert";
    const dependency = this.#pendingTransfer;
    const clipboard = state.page.clipboard?.token ?? null;
    const pasteBlocked = this.#barPasteBlock(target, clipboard, dependency);
    if (paste && pasteBlocked) return Promise.resolve(this.#barRefusal(command, pasteBlocked));
    const transfer: BarTransfer | null =
      command === "copy" || command === "cut" ? { kind: "bars", owner: this.#clipboardOwner, token: null } : null;
    return this.#enqueueBars(
      async () => {
        const current = this.#now();
        if (this.#refuseBeatCommand()) return;
        if (current.page.score.nonlinearForm) return this.#barRefusal(command, NONLINEAR_BARS);
        if (paste && dependency && (!dependency.token || dependency.token !== current.page.clipboard?.token)) {
          return this.#barRefusal(command, "Copy or Cut those bars successfully before pasting.");
        }
        if (!sameBarTarget(current, target) || (insertion && !insertion.placed(current))) {
          return this.#barRefusal(command, STALE_BARS);
        }
        if (current.barDecision) return this.#barRefusal(command, "Finish or cancel the current bar confirmation.");
        const token = dependency?.token ?? clipboard;
        const pasteBlocked = this.#barPasteBlock(target, token);
        if (paste && pasteBlocked) return this.#barRefusal(command, pasteBlocked);
        if (paste && !token) return this.#barRefusal(command, "Copy or Cut bars before pasting.");
        if (paste && (dependency?.token ?? clipboard) !== current.page.clipboard?.token) {
          return this.#barRefusal(command, "Copied bars changed. Try Paste again.");
        }
        if (command === "delete") {
          if (barCount(target) === current.page.score.measureCount) {
            return this.#barRefusal(command, "Keep at least one bar in the score.");
          }
          const scope = current.page.score.parts.length > 1 ? "all tracks" : "the score";
          this.#confirmBars("delete", target, clipboard, `Delete ${barQuantity(barCount(target))} from ${scope}?`);
          return;
        }
        if (insertion) this.setFollowing(false);
        const installed = await this.#sendBars(
          command,
          target,
          paste ? token : null,
          false,
          transfer,
          insertion?.options,
        );
        if (transfer) transfer.token = installed;
      },
      { command, transfer },
    );
  }

  /** Observe with subscribeBeatAvailability to include window clipboard ownership changes. */
  canPasteBars = (): boolean => {
    const state = this.#state;
    if (!state?.page.clipboard || state.page.score.nonlinearForm || this.beatCommandsBlocked()) return false;
    const target = barTarget(state);
    return !!target && !this.#barPasteBlock(target, state.page.clipboard.token);
  };

  #barPasteBlock(target: BarTarget, token: string | null, dependency: BarTransfer | null = null): string | null {
    const pending = this.#clipboard.pending;
    if (pending && pending !== dependency) return CLIPBOARD_PENDING;
    if (!dependency && !target.range && !this.#clipboard.allowsBareBars(this.#clipboardOwner, target.session, token)) {
      return "Copy or Cut bars in this score before pasting here.";
    }
    return null;
  }

  resolveBars(
    accept: boolean,
    decision: NonNullable<EditorState["barDecision"]>,
    onRetryReady?: () => void,
  ): Promise<void> {
    if (decision.command === "pasteBeats") return this.#resolvePassage(accept, decision, onRetryReady);
    const confirmation = this.#barConfirmation;
    if (!confirmation || confirmation.decision !== decision) return Promise.resolve();
    if (!accept) {
      this.#cancelBarDecision();
      return Promise.resolve();
    }
    if (this.#refuseBeatCommand()) return Promise.resolve();
    const { command } = confirmation.decision;
    return this.#enqueueBars(
      async () => {
        if (this.#refuseBeatCommand()) return;
        const { target, clipboard } = confirmation;
        const state = this.#now();
        if (
          this.#barConfirmation !== confirmation ||
          state.page.score.nonlinearForm ||
          !sameBarTarget(state, target) ||
          (state.page.clipboard?.token ?? null) !== clipboard
        )
          return;
        this.#cancelBarDecision();
        const blocked = command === "paste" && this.#barPasteBlock(target, clipboard);
        if (blocked) return this.#barRefusal(command, blocked);
        await this.#sendBars(command, target, command === "paste" ? clipboard : null, command === "paste");
      },
      { command },
    );
  }

  #confirmBars(
    command: BarConfirmation["decision"]["command"],
    target: BarTarget,
    clipboard: string | null,
    message: string,
  ): void {
    this.#protectWaitingUndo();
    const decision = Object.freeze({ command, message });
    this.#barConfirmation = { decision, target, clipboard };
    this.#update({ barDecision: decision, barNotice: null });
  }

  #cancelBarDecision(): void {
    this.#barConfirmation = null;
    this.#passageConfirmation = null;
    this.#update({ barDecision: null, barNotice: null });
  }

  #barNotice(message: string): void {
    this.#update({ barNotice: message });
  }

  #barRefusal(command: BarCommand | undefined, message: string): void {
    if (command && command !== "copy") this.#protectWaitingUndo();
    this.#barNotice(message);
  }

  #barBlock(navigation: boolean, passageWork = false): string | null {
    if (this.#passageSubmission) return passageWait(this.#passageSubmission);
    if (this.#passageQueued && !passageWork) return "Wait for the current beat action to finish.";
    if (this.#answer) return "Answer or cancel the current score question first.";
    if (!navigation && this.#state?.typed) return "Press Enter to finish the fret or Escape to cancel it first.";
    return (
      this.#projectBlock() ??
      (this.#project.prompt ? "Finish the open project decision first." : null) ??
      (this.#importDecision ? "Check the pending import result first." : null) ??
      (this.#opening ? "Wait for the score to open." : null)
    );
  }

  #enqueueBars(
    work: () => Promise<unknown>,
    {
      transfer = null,
      command,
    }: {
      transfer?: BarTransfer | null;
      command?: BarCommand;
    } = {},
  ): Promise<void> {
    if (!this.#state || this.#barOwnerRetired) return Promise.resolve();
    const blocked = this.#barBlock(false);
    if (blocked) {
      this.#barRefusal(command, blocked);
      if (command && command !== "copy" && !this.#answer) {
        void this.#enqueue(async () => this.#protectWaitingUndo()).catch(() => {});
        return this.idle();
      }
      return Promise.resolve();
    }
    if (this.#barSubmission?.uncertain) return this.#queueBarRecovery(false);
    if (transfer) {
      if (!this.#clipboard.begin(transfer)) return Promise.resolve(this.#barRefusal(command, CLIPBOARD_PENDING));
      this.#pendingTransfer = transfer;
    }
    const score = this.#state.page.score;
    const moves = this.#lostMoves;
    const click = this.#pendingClick;
    void this.#enqueue(async () => {
      try {
        if (!sameAuthority(score, this.#now().page.score) || moves !== this.#lostMoves || (click && !click.placed)) {
          return this.#barRefusal(command, STALE_BARS);
        }
        const blocked = this.#barBlock(false);
        if (blocked) return this.#barRefusal(command, blocked);
        if (this.#barOwnerRetired || this.#barSubmission?.uncertain) return;
        await work();
      } finally {
        if (transfer && this.#pendingTransfer === transfer) this.#pendingTransfer = null;
        if (transfer && this.#barSubmission?.transfer !== transfer) this.#clipboard.finish(transfer);
      }
    }).catch(() => {});
    return this.idle();
  }

  async #sendBars(
    command: BarCommand,
    target: BarTarget,
    clipboard: string | null,
    replace = false,
    transfer: BarTransfer | null = null,
    insert?: BarInsertion,
  ): Promise<string | null> {
    const { session, revision, from, to } = target;
    const action: BarAction = {
      do: "bars",
      command,
      from,
      to,
      ...(clipboard ? { clipboard } : {}),
      ...(replace ? { replace } : {}),
      ...(insert ? { insert } : {}),
    };
    const submission: BarSubmission = {
      intent: { session, expected: revision, operation: newOperation(), action },
      request:
        command === "copy"
          ? this.#request(this.#caretRequest())
          : this.#request({ number: from.number, onset: "first" }),
      target,
      transfer,
      pending: 0,
      reading: false,
      uncertain: false,
      acceptedRevision: null,
      placement: null,
      storageError: null,
    };
    this.#barSubmission = submission;
    this.#barNotice("Applying bar action…");
    const result = await this.#attemptBars(submission, BAR_ATTEMPTS);
    if (!result && !submission.acceptedRevision && !submission.storageError) {
      const retry = await this.#ask({
        kind: "lost",
        message:
          "No bar action answer came. Press Enter to retry the same action, or Escape to check without submitting.",
      });
      if (retry !== null) {
        this.#protectWaitingUndo();
        this.#lostTargetThrough = this.#lastGesture;
        return this.#retryBars(submission);
      }
    }
    return this.#takeBarAnswer(submission, result);
  }

  async #attemptBars(submission: BarSubmission, limit: number): Promise<BarRecovery> {
    for (let attempt = 0; attempt < limit && submission.pending < MAX_PENDING_BAR_ATTEMPTS; attempt += 1) {
      try {
        return await attemptBar(this.#port, submission);
      } catch (error) {
        if (error instanceof CallError) return error;
        submission.uncertain = true;
        if (submission.acceptedRevision || submission.storageError) return null;
      }
    }
    return null;
  }

  #queueBarRecovery(retry: boolean): Promise<void> {
    const submission = this.#barSubmission;
    if (!submission || this.#barRecoveryQueued || this.#barBlock(false)) return this.idle();
    this.#barRecoveryQueued = true;
    void this.#enqueue(async () => {
      try {
        if (this.#barSubmission !== submission || this.#barBlock(false)) return;
        if (retry) await this.#retryBars(submission);
        else await this.#refreshBars(submission);
      } finally {
        this.#barRecoveryQueued = false;
      }
    }).catch(() => {});
    return this.idle();
  }

  async #retryBars(submission: BarSubmission): Promise<string | null> {
    await this.#refreshBars(submission);
    if (this.#barSubmission !== submission) return null;
    // A confirmed batch needs a checked drawing, never another write.
    if (submission.intent.action.insert && submission.acceptedRevision !== null) return null;
    if (submission.pending >= MAX_PENDING_BAR_ATTEMPTS) {
      this.#barNotice("The original bar requests are still pending. Press Enter to check again.");
      return null;
    }
    this.#barNotice("Checking the same bar action…");
    return this.#takeBarAnswer(submission, await this.#attemptBars(submission, 1));
  }

  async #takeBarAnswer(submission: BarSubmission, result: BarRecovery): Promise<string | null> {
    const { intent, target } = submission;
    const { command, clipboard, replace } = intent.action;
    const before = this.#now();
    if (this.#barSubmission !== submission || !sameAuthority(before.page.score, target)) return null;
    this.#checkBarStorage(submission);

    if (result instanceof CallError && result.reason === "closedSession") {
      this.#loseBarAuthority();
      return null;
    }
    if (
      result instanceof CallError &&
      definiteSubmitFailure(result) &&
      !submission.uncertain &&
      submission.pending === 0 &&
      submission.acceptedRevision === null
    ) {
      this.#finishBars(submission);
      this.#protectWaitingUndo();
      this.#barNotice(result.message);
      return null;
    }
    if (result === null || result === "malformed" || result instanceof CallError) {
      return this.#reconcileBars(submission, result instanceof CallError ? result.message : CHECK_BARS);
    }
    const { reply, page } = result;
    if (sameAuthority(page.score, before.page.score) && !repeatWindowsAgree(before.page.score, page.score))
      return this.#reconcileBars(submission, CHECK_BARS);
    // Refusal of the exact request resolves it only once other submits have
    // settled and neither their receipts nor this page show an acceptance.
    if (
      reply.result === "refused" &&
      page.score.revision === intent.expected &&
      submission.pending === 0 &&
      submission.acceptedRevision === null &&
      page.lastOperation !== intent.operation &&
      page.clipboard?.token !== intent.operation
    ) {
      this.#finishBars(submission);
      this.#update({ page: { ...before.page, clipboard: page.clipboard ?? null } });
      if (
        command === "paste" &&
        !replace &&
        reply.refusal.reason === "replaceRequired" &&
        clipboard &&
        clipboard === page.clipboard?.token &&
        sameBarTarget(this.#now(), target)
      ) {
        const message =
          before.page.score.parts.length > 1
            ? "Replace the contents of the selected bars across all tracks?"
            : reply.refusal.message;
        this.#confirmBars(command, target, clipboard, message);
      } else {
        this.#barRefusal(command, reply.refusal.message);
      }
      return null;
    }
    if (
      reply.result !== "done" ||
      reply.operation !== intent.operation ||
      submission.acceptedRevision !== reply.revision ||
      reply.revision !== page.score.revision ||
      (reply.change.kind === "edited" && page.lastOperation !== intent.operation)
    ) {
      return this.#reconcileBars(submission, reply.result === "stale" ? STALE_BARS : CHECK_BARS);
    }

    this.#barSubmission = null;
    if (command === "copy") {
      this.#update({ page: { ...before.page, clipboard: page.clipboard ?? null } });
    } else {
      this.#show(page);
      this.clearRange();
      this.#select();
    }
    if (page.lastOperation === intent.operation) this.#waitingUndo = null;

    if (command === "copy" || command === "cut") {
      const installed = page.clipboard;
      if (!installed || installed.token !== intent.operation || installed.count !== barCount(target)) {
        this.#finishBars(submission);
        this.#barRefusal(command, "The copied bars changed before this action finished.");
        return null;
      }
      this.#finishBars(submission, installed.token);
      this.#barNotice(`${command === "copy" ? "Copied" : "Cut"} ${barQuantity(installed.count)}.`);
      return installed.token;
    }
    this.#finishBars(submission);
    this.#update({ barNotice: null });
    return null;
  }

  async #reconcileBars(submission: BarSubmission, message: string): Promise<null> {
    submission.uncertain = true;
    this.#protectWaitingUndo();
    this.#lostTargetThrough = this.#lastGesture;
    await this.#refreshBars(submission, message);
    return null;
  }

  async #readBarRecoveryPage(submission: BarSubmission, caret: CaretRequest, number?: number): Promise<Page> {
    const { intent } = submission;
    submission.reading = true;
    try {
      return await this.#port.read(intent.session, this.#request(caret, number));
    } catch (error) {
      if (intent.action.insert && error instanceof CallError && error.reason === "projectUncertain") {
        submission.storageError = error;
        const ownsSession = () => !this.#barOwnerRetired && this.#state?.page.score.session === intent.session;
        if (submission.placement?.signal.aborted && ownsSession()) {
          // Finish any newer project action before publishing the old read's storage warning.
          void this.#enqueue(async () => {
            if (ownsSession()) this.#projectUncertain(error.message);
          }).catch(() => {});
        }
      }
      throw error;
    } finally {
      submission.reading = false;
    }
  }

  async #locateInsertedBar(submission: BarSubmission, before: EditorState, message: string): Promise<void> {
    const signal = submission.placement?.signal;
    if (!signal || signal.aborted) return;
    const { intent } = submission;
    const { session } = intent;
    const { command, from, to } = intent.action;
    const number = command === "insertBefore" ? from.number : to.number + 1;
    const { page } = before;
    let dismiss = () => {};
    const dismissed = new Promise<undefined>((resolve) => {
      dismiss = () => resolve(undefined);
    });
    signal.addEventListener("abort", dismiss, { once: true });
    const focused = await withinProjectWait(
      () => Promise.race([this.#readBarRecoveryPage(submission, { number, onset: "first" }, number), dismissed]),
      "No score page came.",
    ).finally(() => signal.removeEventListener("abort", dismiss));
    if (this.#barSubmission !== submission || this.#now().page !== page || this.#opening) return;
    this.#checkBarStorage(submission);
    if (!verifiedPage(focused, session, page.score.revision)) return;

    if (focused.score.revision !== page.score.revision) {
      // The old bar number may now name different music. Keep the last checked caret if it still exists.
      const previous = currentStop(before);
      const caret = focused.stops.findIndex(
        (stop) => stop?.measure === previous.measure && stop.onset === previous.onset && listedBar(focused.score, stop),
      );
      if (!this.#show(focused, caret < 0 ? focused.caret : caret, { range: null })) return;
      this.#select(before.selected);
      this.#finishBars(submission);
      this.#barNotice("The score changed after insertion. Review the current bars.");
      return;
    }
    const stop = focused.stops[focused.caret];
    if (
      focused.lastOperation !== intent.operation ||
      focused.staff !== page.staff ||
      focused.voice !== page.voice ||
      stop?.number !== number ||
      stop.onset !== "0" ||
      !this.#show(focused, focused.caret, { range: null })
    )
      return;
    this.#select();
    this.#finishBars(submission);
    this.#barNotice(message);
  }

  async #refreshBars(submission: BarSubmission, message = CHECK_BARS): Promise<void> {
    this.#checkBarStorage(submission);
    const before = this.#now();
    const { session, revision } = before.page.score;
    const { intent, acceptedRevision } = submission;
    if (this.#opening > 0 || session !== intent.session || this.#barSubmission !== submission) return;
    const retryNotice = () => this.#barNotice(submission.placement ? LOCATE_INSERTED_BARS : RETRY_BARS);
    if (submission.reading) return retryNotice();
    const read = (caret: CaretRequest) =>
      withinProjectWait(() => this.#readBarRecoveryPage(submission, caret), "No score page came.");
    try {
      if (submission.placement) {
        await this.#locateInsertedBar(submission, before, message);
        return;
      }
      const page = await read(this.#caretRequest()).catch((error: unknown) => {
        if (error instanceof CallError && error.reason === "unknownName") {
          return read({ number: currentStop(before).number, onset: "first" });
        }
        throw error;
      });
      this.#checkBarStorage(submission);
      if (
        !verifiedPage(page, session, revision) ||
        (page.score.revision === revision && !repeatWindowsAgree(before.page.score, page.score))
      ) {
        retryNotice();
        return;
      }
      // A checked read is conclusive only if it fences the old expected revision
      // or if the same operation is already known to have reached this authority.
      if (
        page.score.revision === intent.expected &&
        page.clipboard?.token !== intent.operation &&
        !(acceptedRevision && revisionAtLeast(page.score.revision, acceptedRevision))
      ) {
        retryNotice();
        return;
      }
      if (
        intent.action.insert &&
        page.lastOperation === intent.operation &&
        page.score.revision === String(BigInt(intent.expected) + 1n)
      ) {
        submission.acceptedRevision = page.score.revision;
        if (!this.#show(page, page.caret, { range: null })) return retryNotice();
        this.#select(before.selected);
        submission.placement = new AbortController();
        this.#barNotice(LOCATE_INSERTED_BARS);
        await this.#locateInsertedBar(submission, this.#now(), message);
        return;
      }
      const installed =
        submission.transfer &&
        page.clipboard?.token === intent.operation &&
        page.clipboard.count === barCount(submission.target)
          ? page.clipboard.token
          : undefined;
      this.#finishBars(submission, installed);
      if (page.score.revision === revision) {
        this.#update({ page: { ...before.page, clipboard: page.clipboard ?? null }, barNotice: message });
      } else {
        this.#show(page);
        this.#select(before.selected);
        this.#barNotice(message);
      }
    } catch (error) {
      if (submission.placement?.signal.aborted) return;
      if (error instanceof CallError && error.reason === "projectUncertain") {
        submission.storageError = error;
        this.#checkBarStorage(submission);
      } else if (error instanceof CallError && error.reason === "closedSession") {
        this.#loseBarAuthority();
      } else if (submission.placement && error instanceof CallError && error.reason === "sessionUnavailable") {
        this.#barNotice(`Could not locate the first new bar. ${error.message} ${LOCATE_INSERTED_BARS}`);
      } else {
        retryNotice();
      }
    }
  }

  #finishBars(submission: BarSubmission, token?: string): void {
    this.#barSubmission = null;
    if (submission.transfer) {
      this.#clipboard.finish(submission.transfer, token ? { session: submission.intent.session, token } : undefined);
    }
  }

  #checkBarStorage(submission: BarSubmission): void {
    if (!submission.storageError) return;
    this.#finishBars(submission);
    throw submission.storageError;
  }

  #closedBarsMessage(): string {
    return this.#state?.page.project?.dirty
      ? "This score is no longer available. Restart Too Loud to check project recovery."
      : "This score is no longer available. Open it again with the score selector. Use Library to reopen a saved project.";
  }

  #loseBarAuthority(): void {
    this.stopPlayback();
    if (this.#barSubmission) this.#finishBars(this.#barSubmission);
    this.#barOwnerRetired = true;
    this.#barConfirmation = null;
    this.#update({
      page: { ...this.#now().page, clipboard: null },
      range: null,
      barDecision: null,
      barNotice: this.#closedBarsMessage(),
    });
  }

  // Entry on the TAB.

  /** One digit waits only while a second one could still name a fret. */
  async #digit(digit: number, guardDraft: boolean): Promise<void> {
    const { typed, page, view } = this.#now();
    const instrument = activePart(page)?.instrument;
    if (instrument?.kind !== "fretted") return;
    if (view !== "tab") this.#changeView("tab");
    const digits = typed + digit;
    const highest = instrument.highestFret - instrument.capo;
    if (typed === "" && digit > 0 && digit * 10 <= highest) {
      // A fret started during preview still needs visible ink if the run ends before it is entered.
      this.#previewDraft = guardDraft;
      return this.#update({ typed: digits });
    }
    await this.#enterFret(Number(digits));
  }

  async #enterFret(fret: number): Promise<boolean> {
    this.#update({ typed: "" });
    const state = this.#now();
    const stop = { string: state.string, fret };
    const cell = currentCell(state);
    if (cell.kind === "notes") {
      const selected = selectedNote(state);
      const note =
        selected?.stop?.string === state.string
          ? selected
          : cell.notes.find((note) => note.stop?.string === state.string);
      return this.#edit(
        note ? { do: "changeFret", note: note.note, stop } : { do: "addFret", event: cell.event, stop },
      );
    }
    return this.#insert(cell, (at, value) => ({ do: "insertFret", at, value, stop }));
  }

  /** Puts a new event into empty time, or in the place of a rest. */
  #insert(cell: Cell, edit: (at: Place, value: WrittenValue) => Edit): Promise<boolean> {
    const state = this.#now();
    if (cell.kind === "rest") {
      return this.#edit({ do: "deleteEvent", event: cell.event }, edit(currentPlace(state), cell.value));
    }
    return this.#edit(edit(currentPlace(state), state.step));
  }

  // Entry on the staff.

  async #letter(letter: Pitch["step"]): Promise<void> {
    const state = this.#now();
    if (state.view !== "staff") return;
    const near = currentBar(state)
      .ladder.filter(({ pitch }) => pitch.step === letter)
      .sort((a, b) => Math.abs(a.place - state.place) - Math.abs(b.place - state.place))[0];
    if (!near) return;
    this.#update({ place: near.place });
    await this.#writePlace("change", near.pitch);
  }

  /** Writes the pitch at the caret: into the selected note, or as a new one. */
  async #writePlace(how: "change" | "add", explicit?: Pitch): Promise<void> {
    const state = this.#now();
    if (state.view !== "staff") return;
    const note = how === "change" ? selectedNote(state) : null;
    const pitch = explicit ?? pitchAtCaret(state, note);
    if (!pitch) return;
    if (note) return this.#changePitch(note, pitch, null);
    const string = isFretted(state) ? state.string : null;
    const cell = currentCell(state);
    if (cell.kind === "notes") {
      await this.#edit({ do: "addWritten", event: cell.event, pitch, string });
      return;
    }
    await this.#insert(cell, (at, value) => ({ do: "insertWritten", at, value, pitch, string }));
  }

  async #semitone(by: -1 | 1): Promise<void> {
    const note = selectedNote(this.#now());
    if (!note?.written) return;
    await this.#changePitch(note, { ...note.written, alteration: note.written.alteration + by }, null);
  }

  /** Plays the same pitch on a neighbouring string. Rust finds the fret. */
  async #otherString(by: -1 | 1): Promise<void> {
    const note = selectedNote(this.#now());
    if (note?.written && note.stop) await this.#changePitch(note, note.written, note.stop.string + by);
  }

  async #changePitch(note: NoteView, pitch: Pitch, string: number | null): Promise<void> {
    await this.#edit({ do: "changePitch", note: note.note, pitch, string });
  }

  // Rests, durations and deletion.

  async #rest(): Promise<void> {
    const state = this.#now();
    const cell = currentCell(state);
    if (cell.kind === "rest") return;
    if (cell.kind === "space") {
      await this.#edit({ do: "insertRest", at: currentPlace(state), value: state.step });
    } else {
      await this.#edit(
        { do: "deleteEvent", event: cell.event },
        { do: "insertRest", at: currentPlace(state), value: cell.value },
      );
    }
  }

  /** Sets the input duration, and the length of the note or rest at the caret. */
  async #setValue(value: WrittenValue): Promise<void> {
    const cell = currentCell(this.#now());
    if (cell.kind !== "space" && !(await this.#edit({ do: "changeDuration", event: cell.event, value }))) return;
    // The acknowledged page still uses the previous input grid while Open is queued.
    if (this.#opening > 0) return;
    this.#update({ step: value });
    if (!(await this.#read(this.#caretRequest()))) this.#lostMoves += 1;
  }

  async #delete(): Promise<void> {
    const state = this.#now();
    const cell = currentCell(state);
    const note = selectedNote(state);
    if (note) await this.#edit({ do: "deleteNote", note: note.note });
    else if (cell.kind === "rest") await this.#edit({ do: "deleteEvent", event: cell.event });
  }

  // The caret.

  async #moveInTime(by: -1 | 1): Promise<void> {
    const state = this.#now();
    const caret = state.caret + by;
    if (state.page.stops[caret]) {
      this.clearRange();
      this.#update({ caret });
      return this.#select();
    }
    if (state.range?.kind !== "beats") this.clearRange();
    await this.#moveToBar(currentStop(state).number + by, by > 0 ? "first" : "last");
  }

  async #moveToBar(number: number, onset: "first" | "last"): Promise<void> {
    const { page, range } = this.#now();
    if (number < 1 || number > page.score.measureCount) return;
    const preserveBeats = range?.kind === "beats";
    if (!preserveBeats) this.clearRange();
    const inBar = page.stops.flatMap((stop, index) => (stop.number === number ? [index] : []));
    const caret = onset === "first" ? inBar[0] : inBar.at(-1);
    if (caret !== undefined) {
      if (preserveBeats) this.clearRange();
      this.#update({ caret });
    } else if (!(await this.#read({ number, onset }, number))) {
      this.#lostMoves += 1;
      return;
    }
    this.#select();
  }

  #moveLine(by: -1 | 1): void {
    this.clearRange();
    const state = this.#now();
    if (state.view === "tab") {
      const instrument = activePart(state.page)?.instrument;
      const strings = instrument?.kind === "fretted" ? instrument.strings.length : 1;
      this.#update({ string: Math.min(strings, Math.max(1, state.string - by)) });
      this.#select();
      return;
    }
    const cell = currentCell(state);
    const notes = cell.kind === "notes" ? cell.notes : [];
    const { ladder } = currentBar(state);
    if (ladder.length === 0) {
      // Drums have no pitches to walk through, only the notes of the chord.
      const next = notes[notes.findIndex(({ note }) => note === state.selected) - by];
      if (next) this.#update({ selected: next.note });
      return;
    }
    const place = state.place + by;
    const inferPlace = usesEnharmonicStaffPlaces(state.page);
    const met = notes.find((note) => placeOf(ladder, note, inferPlace) === place);
    if (!met && !ladder.some((step) => step.place === place)) return;
    // The caret picks up the note it meets. Until then the selected one stays,
    // because the new place may become its pitch.
    this.#update({ place, selected: met?.note ?? state.selected });
  }

  #changeView(view: View): void {
    const state = this.#now();
    if (state.view === view || (view === "tab" && !isFretted(state))) return;
    const note = selectedNote(state);
    this.#update({ view, string: note?.stop?.string ?? state.string });
    this.#select(note?.note);
  }

  /**
   * Moves the caret to a click. The score may have changed since, but its names
   * still say which place was meant. If that place is gone, so is the meaning
   * of the keys that were typed after the click. If a longer note covers the
   * place by now, the click means that note.
   */
  async #click(click: Click): Promise<boolean> {
    const { score, staff, measure, onset, inside } = click;
    const { page } = this.#now();
    const listed = page.stops.findIndex((stop) => stop.measure === measure && stop.onset === onset);
    let targetPage = page;
    let caret: number | undefined = listed;
    if (staff !== page.staff || listed < 0) {
      // Rust lists the places of one staff at a time. It also knows which note covers the place by now.
      const bar = score.measures.find((bar) => bar.measure === measure)?.number;
      const next = await this.#readProjection({ measure, onset }, bar, staff);
      if (!next) return false;
      targetPage = next;
      caret = next.caret;
    }
    if (inside) {
      const { stops, voice } = targetPage;
      const then = cellIn(score, staff, voice, measure, inside.cell);
      const own = cellIn(targetPage.score, staff, voice, measure, inside.cell);
      const isSame = JSON.stringify([then?.onset, then?.value]) === JSON.stringify([own?.onset, own?.value]);
      const distance = (index: number) => Math.abs((stops[index]?.within ?? 0) - inside.within);
      const places = stops.flatMap((stop, index) =>
        isSame && stop.measure === measure && stop.cell === inside.cell ? [index] : [],
      );
      caret = places.sort((a, b) => distance(a) - distance(b))[0];
    }
    if (caret === undefined) return false;
    const stop = targetPage.stops[caret];
    if (!stop || stop.measure !== measure) return false;
    const cell = cellIn(targetPage.score, staff, targetPage.voice, measure, stop.cell);
    if (!cell || (click.note !== null && !hasTarget(cell, click.note, null))) return false;
    if (targetPage !== page && !this.#show(targetPage, caret)) return false;
    this.#placeClick(this.#now(), click, caret, null);
    return true;
  }

  #placeClick(now: EditorState, click: Click, caret: number, range: BeatRange | null): void {
    const { ladder } = currentBar({ ...now, caret });
    this.#update({
      caret,
      range,
      barNotice: null,
      view: click.view,
      string: click.string ?? now.string,
      place: click.place === null ? now.place : nearestPlace(ladder, click.place),
    });
    this.#select(click.note ?? undefined);
  }

  /**
   * Finds the note that belongs to the caret and lines the caret up with it.
   *
   * On the TAB that is the note on the string of the caret. On the staff it is
   * the wanted note, else the nearest one.
   */
  #select(wanted?: Name | null): void {
    this.#update(caretNotePlacement(this.#now(), wanted));
  }

  // The calls to Rust.

  async #edit(...edits: Edit[]): Promise<boolean> {
    const { selected } = this.#now();
    const reply = await this.#submit({ do: "edit", edits });
    if (reply?.result === "done") return true;
    const pitch = edits.flatMap((edit) => ("pitch" in edit ? [edit.pitch] : []))[0];
    if (!pitch) return false;
    if (reply?.result === "refused" && reply.refusal.choices.length > 0) {
      const { message, choices } = reply.refusal;
      const choice = choices[(await this.#ask({ kind: "choose", message, choices, picked: 0, pitch })) ?? -1];
      if (choice)
        return this.#edit(...edits.map((edit) => ("string" in edit ? { ...edit, string: choice.string } : edit)));
    }
    this.#select(selected);
    return false;
  }

  async #submitTechnique(
    edit: LocalTechniqueEdit,
    before: EditorState,
    owner: symbol,
    activation: number | undefined,
  ): Promise<void> {
    const { session, revision } = before.page.score;
    const command = Object.freeze({ ...edit });
    const intent = Object.freeze({
      session,
      expected: revision,
      operation: newOperation(),
      action: Object.freeze({ do: "edit", edits: Object.freeze([command]) } as const),
    });
    const submission: TechniqueSubmission = {
      before,
      edit: command,
      intent,
      request: frozenRequest(this.#request(this.#caretRequest())),
      observedRevision: revision,
      pending: 0,
      uncertain: false,
      authority: { unavailable: false, terminal: null },
      tentativeRefusal: null,
      ownsPlace: () => {
        const live = this.#state;
        return (
          this.#techniqueSubmission === submission &&
          this.#opening === 0 &&
          !this.#barOwnerRetired &&
          this.#inputOwner === owner &&
          live?.page === before.page &&
          sameDraftPlacement(before, live) &&
          live.range === before.range &&
          live.typed === before.typed
        );
      },
    };
    this.#techniqueSubmission = submission;
    const current = this.#techniqueCurrent(submission, activation);
    if (!(await this.#deliverTechnique(submission, current))) {
      submission.uncertain = true;
      this.#protectWaitingUndo();
      this.stopPlayback();
      if (current()) await this.#checkTechnique(submission, current, false);
    }
  }

  #techniqueCurrent(submission: TechniqueSubmission, activation: number | undefined): () => boolean {
    return () =>
      submission.ownsPlace() &&
      (!this.#documents || (activation !== undefined && this.#documents.activationOf(this) === activation));
  }

  #observeDeliveredAuthority(authority: SubmissionAuthority, source: Page, error: unknown): void {
    observeSubmissionAuthority(authority, error);
    if (!(error instanceof CallError) || error.reason !== "projectUncertain" || !source.project) return;
    const project = source.project.id;
    const session = source.score.session;
    const ownsProject = () => {
      const current = this.#state?.page;
      return (
        authority.terminal?.reason !== "closedSession" &&
        !this.#barOwnerRetired &&
        current?.score.session === session &&
        current.project?.id === project
      );
    };
    if (!ownsProject()) return;

    // The delivery's own question may be blocking the editor queue. Other questions
    // retain their handlers. The custody update itself always runs in that queue.
    authority.retireDecision?.();
    void this.#enqueue(async () => {
      if (ownsProject() && this.#project.status !== "uncertain") this.#projectUncertain(error.message);
    }, false).catch(() => {});
  }

  async #askSubmission(question: Question, authority: SubmissionAuthority): Promise<number | null> {
    const decision = this.#ask(question);
    const answer = this.#answer;
    const retire = () => {
      if (answer && this.#answer === answer) answer(null);
    };
    authority.retireDecision = retire;
    try {
      return await decision;
    } finally {
      if (authority.retireDecision === retire) delete authority.retireDecision;
    }
  }

  async #deliverTechnique(submission: TechniqueSubmission, current: () => boolean): Promise<boolean> {
    const { before, intent, request } = submission;
    if (!current() || submission.pending >= 2) return false;
    submission.tentativeRefusal = null;
    try {
      const { reply, page, beatClipboard } = await withinProjectWait(async () => {
        submission.pending += 1;
        try {
          return await this.#port.submit(intent, request);
        } catch (error) {
          this.#observeDeliveredAuthority(submission.authority, before.page, error);
          if (
            submission.authority.terminal &&
            (submission.authority.terminal.reason === "closedSession" || !before.page.project)
          ) {
            // The delivery can settle after its deadline and after the check's Read.
            void this.#enqueue(async () => {
              this.#techniqueAuthorityFailure(submission);
            }).catch(() => {});
          }
          throw error;
        } finally {
          submission.pending -= 1;
        }
      }, "No technique edit answer came.");
      if (this.#techniqueAuthorityFailure(submission)) return true;
      if (
        !current() ||
        beatClipboard !== undefined ||
        !checkedTechniquePage(submission, page) ||
        !revisionAtLeast(page.score.revision, submission.observedRevision)
      )
        return false;
      if (reply.result === "done") {
        if (
          Object.keys(reply).length === 4 &&
          verifiedInPlaceEditReceipt(intent, reply) &&
          Object.keys(reply.change).length === 4 &&
          (confirmsTechnique(submission, page) ||
            (page.score.revision !== reply.revision && supersedesTechnique(submission, page)))
        ) {
          // A held reply may still carry the page from before a later Undo.
          submission.observedRevision = page.score.revision;
          this.stopPlayback();
          await this.#checkTechnique(submission, current, false);
          return true;
        }
        return false;
      }
      if (
        reply.result === "refused" &&
        Object.keys(reply).length === 2 &&
        typeof reply.refusal?.reason === "string" &&
        typeof reply.refusal.message === "string" &&
        Object.keys(reply.refusal).length === 3 &&
        Array.isArray(reply.refusal.choices) &&
        reply.refusal.choices.length === 0 &&
        unchangedTechniquePage(before, page)
      ) {
        // A refusal names no operation. Check the current score before clearing protection.
        submission.tentativeRefusal = reply.refusal.message;
        await this.#checkTechnique(submission, current, false);
        if (current()) this.stopPlayback();
        return true;
      }
    } catch (error) {
      if (!current()) return false;
      if (this.#techniqueAuthorityFailure(submission)) return true;
      if (
        error instanceof CallError &&
        definiteSubmitFailure(error) &&
        !submission.uncertain &&
        submission.pending === 0
      ) {
        this.#techniqueSubmission = null;
        this.#protectWaitingUndo();
        this.#update({ problem: { kind: "refused", message: error.message } });
        return true;
      }
    }
    submission.uncertain = true;
    return false;
  }

  /** Read first on every check. An authoritative matching page makes another delivery unnecessary. */
  async #checkTechnique(submission: TechniqueSubmission, current: () => boolean, retry: boolean): Promise<void> {
    const { before, request } = submission;
    if (this.#techniqueAuthorityFailure(submission)) return;
    const deliveryPendingAtRead = submission.pending !== 0;
    const page = await this.#readRecoveryPlacement(
      before,
      request,
      current,
      (error) => observeSubmissionAuthority(submission.authority, error),
      validTechniqueProjection,
    );
    if (!current() || this.#techniqueAuthorityFailure(submission)) return;
    if (
      page &&
      verifiedRequestedWindow(page, request) &&
      revisionAtLeast(page.score.revision, submission.observedRevision)
    ) {
      submission.observedRevision = page.score.revision;
      if (confirmsTechnique(submission, page) && this.#installTechnique(submission, page, true)) return;
      if (supersedesTechnique(submission, page) && this.#installTechnique(submission, page, false)) return;
      if (unchangedTechniquePage(before, page)) {
        const message = submission.tentativeRefusal;
        // An older delivery could commit after the read captured its snapshot.
        if (message !== null && !submission.uncertain && !deliveryPendingAtRead && submission.pending === 0) {
          this.#protectWaitingUndo();
          this.#techniqueSubmission = null;
          this.#update({ problem: { kind: "refused", message } });
          return;
        }
        if (retry && (await this.#deliverTechnique(submission, current))) return;
      }
    }
    if (current()) this.#update({ problem: { kind: "refused", message: TECHNIQUE_UNKNOWN } });
  }

  #installTechnique(submission: TechniqueSubmission, page: Page, confirmed: boolean): boolean {
    if (
      !submission.ownsPlace() ||
      !this.#show(page, page.caret, {
        problem: confirmed
          ? null
          : { kind: "refused", message: "The score changed while checking the technique edit. Select the tone again." },
      })
    )
      return false;
    this.#techniqueSubmission = null;
    if (confirmed) this.#waitingUndo = null;
    else this.#protectWaitingUndo();
    this.#select(confirmed ? submission.edit.note : undefined);
    return true;
  }

  #techniqueAuthorityFailure(submission: TechniqueSubmission): boolean {
    const error = submission.authority.terminal;
    if (!submission.ownsPlace() || !error) return false;
    this.#techniqueSubmission = null;
    this.#protectWaitingUndo();
    if (error.reason === "closedSession") {
      this.#loseBarAuthority();
    } else {
      this.stopPlayback();
      this.#projectUncertain(error.message);
    }
    return true;
  }

  async #submit(action: Action): Promise<Reply | null> {
    const before = this.#now();
    const technique = action.do === "edit" ? action.edits.find(isTechniqueEdit) : undefined;
    const vibrato =
      action.do === "edit"
        ? action.edits.find((edit) => edit.do === "setVibrato" || edit.do === "setTremoloBarVibrato")
        : undefined;
    const barVibrato = vibrato?.do === "setTremoloBarVibrato";
    let strength: FrettedVibrato | undefined;
    if (vibrato?.vibrato === "off") {
      const cell = barVibrato ? currentCell(before) : null;
      strength = cell?.kind === "notes" ? cell.tremoloBarVibrato : selectedNote(before)?.vibrato;
    } else {
      strength = vibrato?.vibrato;
    }
    const dynamic =
      action.do === "edit" && action.edits.some((edit) => edit.do === "setDynamic" || edit.do === "removeDynamic");
    const tie = action.do === "edit" ? action.edits.find((edit) => edit.do === "setTie") : undefined;
    const transition = action.do === "edit" ? action.edits.find((edit) => edit.do === "setTransition") : undefined;
    const techniqueNote = vibrato?.do === "setVibrato" ? vibrato.note : technique?.note;
    const anchoredNote =
      tie || transition || barVibrato ? before.selected : (techniqueNote ?? (dynamic ? before.selected : null));
    const { session, revision } = before.page.score;
    const intent: Intent = { session, expected: revision, operation: newOperation(), action };
    // A musical history step follows its changed region in Rust. Song information has no region.
    const request = this.#request(this.#caretRequest());
    const owner = this.#inputOwner;
    const activation = this.#documents?.activationOf(this);
    const samePlacement = (live: EditorState) => sameDraftPlacement(before, live) && live.range === before.range;
    const active = () => {
      const live = this.#state;
      return this.#documents?.activationOf(this) === activation && !!live && samePlacement(live);
    };
    // A queued legacy Open still owns the old page until it actually replaces it.
    const current = (acknowledged = false) =>
      !this.#barOwnerRetired &&
      this.#inputOwner === owner &&
      this.#state?.page === before.page &&
      (this.#opening === 0 || (acknowledged && active()));
    const transitionCurrent = transition ? () => current() && active() : undefined;
    const authority: SubmissionAuthority = { unavailable: false, terminal: null };
    const check = (requireFence: () => boolean) => {
      const live = this.#state;
      if (!live || !current()) return Promise.resolve(false);
      const same = samePlacement(live);
      return this.#refresh(
        intent.operation,
        live,
        same ? anchoredNote : null,
        same ? request : this.#request(this.#caretRequest()),
        owner,
        !!transition,
        requireFence,
        authority,
      );
    };
    const submit = async () => {
      const result = await this.#port.submit(intent, request);
      if (!transition || !transitionCurrent) return result;
      if (verifiedTransitionReply(intent, result, transition, before, request)) return result;
      if (recoverableTransitionReply(intent, result, before, request)) {
        // A repaired receipt does not authorize displaying its fallback lane.
        const page = await this.#readRecoveryPlacement(before, request, transitionCurrent);
        if (
          page &&
          revisionAtLeast(page.score.revision, result.page.score.revision) &&
          !hasTransitionLane(page, before.page) &&
          verifiedRequestedWindow(page, request) &&
          validTransitionProjection(page)
        )
          return { ...result, page };
      }
      throw new Error("Invalid transition reply.");
    };
    const reconcile = async (changed: boolean) => {
      while (current()) {
        this.#assertSubmissionAuthority(authority);
        if (await check(() => changed)) return;
        if (!current()) return;
        this.#assertSubmissionAuthority(authority);
        await this.#askSubmission(
          {
            kind: "lost",
            message: "The score action needs a current score page. Press Enter or Escape to check the same action.",
          },
          authority,
        );
      }
    };
    const answer = await this.#reachSubmission(intent, before.page, submit, current, active, authority, check);
    if (!answer || !current(answer.reply.result === "done")) return null;
    const { reply, page: projected } = answer;
    const history = action.do === "undo" || action.do === "redo";
    const checkedHistory =
      history &&
      reply.result === "done" &&
      reply.change.kind !== "unchanged" &&
      projected.score.revision === reply.revision;
    let page = projected;
    if (current() && active() && checkedHistory) {
      if (
        projected.staff === request.staff &&
        projected.voice === request.voice &&
        changedActiveFrettedNeck(before.page, projected)
      ) {
        page = await this.#retainRetuneCaret(before, projected, request);
      } else if (action.do === "redo") {
        page = await this.#followRestoredVoice(before.page, projected, request);
      }
    }
    if (!current(reply.result === "done")) return null;
    this.#assertSubmissionAuthority(authority);
    const changed = reply.result === "done" && reply.change.kind !== "unchanged";
    if (!active()) {
      // The score still owns its commit. Its previous activation no longer owns placement.
      if (changed) await reconcile(true);
      return null;
    }
    const through = this.#lastGesture;
    const lostTone = anchoredNote !== null && lostNoteTarget(before, page, anchoredNote);
    if (lostTone) this.#lostTargetThrough = through;
    const inputFence = lostTone ? { noteInputRevision: page.score.revision } : undefined;
    const sameRevisionHistory = history && sameAuthority(before.page.score, page.score);
    if (
      page.project?.id !== before.page.project?.id ||
      !(sameRevisionHistory ? this.#canShow(page) : this.#show(page, page.caret, inputFence))
    ) {
      this.#protectWaitingUndo();
      await reconcile(changed);
      return null;
    }
    if (sameRevisionHistory) this.#update({ page: { ...before.page, clipboard: page.clipboard ?? null } });
    if (lostTone) this.#select();
    if (reply.result === "done") {
      if (page.lastOperation === intent.operation) this.#waitingUndo = null;
      else if (reply.change.kind !== "unchanged") this.#protectWaitingUndo();
      if (lostTone) return reply;
      const created =
        !dynamic && !tie && !transition && !barVibrato && reply.change.kind === "edited" ? reply.change : null;
      const restored =
        history &&
        !sameRevisionHistory &&
        (reply.change.kind === "undone" || reply.change.kind === "redone") &&
        reply.revision === page.score.revision &&
        activePart(before.page)?.part !== activePart(page)?.part
          ? currentCell(this.#now())
          : null;
      const onlyNote = restored?.kind === "notes" && restored.notes.length === 1 ? restored.notes[0] : null;
      const note = onlyNote?.stop
        ? onlyNote.note
        : (created?.notes[0] ?? (created?.events[0] ? null : before.selected));
      if (reply.revision !== page.score.revision) {
        const event = created?.events[0] ?? currentStop(before).event;
        if (!hasTarget(currentCell(this.#now()), note, event)) {
          this.#lostTargetThrough = through;
          this.#select();
          return null;
        }
      }
      this.#select(note);
      if (history) this.clearRange();
    } else if (reply.result === "refused") {
      this.#protectWaitingUndo();
      this.#update({ problem: { kind: "refused", message: reply.refusal.message } });
    } else if (transition) {
      this.#protectWaitingUndo();
      this.#update({
        problem: { kind: "refused", message: "The score changed. Select the tone and choose the transition again." },
      });
    } else if (dynamic || tie) {
      this.#protectWaitingUndo();
      const tieTool = tie?.to === anchoredNote ? "Remove tie from previous note" : "Tie";
      const message = tie
        ? `The score changed. Select the tone on the current score and try ${tieTool} again.`
        : "The score changed. Choose the dynamic again on the current score.";
      this.#update({ problem: { kind: "refused", message } });
    } else if (technique || vibrato) {
      this.#protectWaitingUndo();
      const label = technique
        ? TECHNIQUES[techniqueKind(technique)]
        : strength
          ? (barVibrato ? TREMOLO_BAR_VIBRATO : VIBRATO)[strength]
          : "Vibrato";
      const message = `The score changed. Select the tone on the current score and try ${label} again.`;
      this.#update({ problem: { kind: "refused", message } });
    } else {
      const message = "The score had changed. Press Enter to do this again, or Escape to leave it.";
      if ((await this.#ask({ kind: "stale", message })) !== null && active()) return this.#submit(action);
    }
    return reply;
  }

  #assertSubmissionAuthority(authority: SubmissionAuthority): void {
    if (!authority.terminal) return;
    if (authority.terminal.reason === "closedSession") this.#loseBarAuthority();
    throw authority.terminal;
  }

  /** Waits for one immutable intent. A timeout ends a wait, not its delivery. */
  async #reachSubmission(
    intent: Intent,
    source: Page,
    send: () => Promise<Submitted>,
    current: (acknowledged?: boolean) => boolean,
    active: () => boolean,
    authority: SubmissionAuthority,
    check: (requireFence: () => boolean) => Promise<boolean>,
  ): Promise<Submitted | null> {
    let pending = 0;
    let uncertain = false;
    let accepted: Submitted | null = null;
    let wake: ((answer: Submitted) => void) | undefined;
    let attempts = BAR_ATTEMPTS;
    let checking: (() => boolean) | undefined;

    const checkedAcceptance = () => {
      if (authority.unavailable) this.#lostTargetThrough = this.#lastGesture;
      return accepted;
    };

    const deliver = async () => {
      pending += 1;
      try {
        const answer = await send();
        if (
          !validSubmissionReply(answer, intent) ||
          answer.page.project?.id !== source.project?.id ||
          !this.#canShow(answer.page)
        ) {
          throw new Error("Invalid score action reply.");
        }
        if (
          answer.reply.result === "done" &&
          (!accepted || revisionAtLeast(answer.page.score.revision, accepted.page.score.revision))
        ) {
          accepted = answer;
          wake?.(answer);
        }
        return answer;
      } catch (error) {
        this.#observeDeliveredAuthority(authority, source, error);
        throw error;
      } finally {
        pending -= 1;
      }
    };

    const requireFence = () => pending > 0 || authority.unavailable;
    while (current()) {
      this.#assertSubmissionAuthority(authority);
      if (accepted) return checkedAcceptance();
      for (
        let attempt = 0;
        attempt < attempts && pending < MAX_PENDING_BAR_ATTEMPTS && current() && (active() || checking?.());
        attempt += 1
      ) {
        try {
          const answer = await withinProjectWait(() => {
            const late = new Promise<Submitted>((resolve) => {
              wake = resolve;
            });
            return Promise.race([deliver(), late]);
          }, "No score action answer came.");
          if (!current(accepted !== null)) return null;
          this.#assertSubmissionAuthority(authority);
          if (accepted) return checkedAcceptance();
          if (pending === 0 && (answer.reply.result === "stale" || !uncertain)) return answer;
          // A refusal of a later replay is not a receipt for an earlier delivery.
          uncertain = true;
          break;
        } catch (error) {
          if (!current(accepted !== null)) return null;
          this.#assertSubmissionAuthority(authority);
          if (accepted) return checkedAcceptance();
          if (error instanceof CallError && definiteSubmitFailure(error) && !uncertain && pending === 0) throw error;
          uncertain = true;
          if (authority.unavailable) break;
        } finally {
          wake = undefined;
        }
      }
      if (!current(accepted !== null)) return null;
      this.#assertSubmissionAuthority(authority);
      if (accepted) return checkedAcceptance();
      const decision = await this.#askSubmission(
        {
          kind: "lost",
          message:
            "The score action result is unknown. Press Enter to check the same action, or Escape to check without submitting.",
        },
        authority,
      );
      if (!current(accepted !== null)) return null;
      this.#assertSubmissionAuthority(authority);
      if (accepted) return checkedAcceptance();
      if (decision === null || pending >= MAX_PENDING_BAR_ATTEMPTS) {
        const fenced = requireFence();
        if (await check(requireFence)) return null;
        if (!current(accepted !== null)) return null;
        this.#assertSubmissionAuthority(authority);
        if (accepted) return checkedAcceptance();
        if (decision === null && !fenced && !requireFence() && !accepted) return null;
        attempts = 0;
      } else {
        const activation = this.#documents?.activationOf(this);
        checking = () =>
          !this.#documents || (activation !== undefined && this.#documents.activationOf(this) === activation);
        attempts = requireFence() ? 1 : BAR_ATTEMPTS;
      }
    }
    return null;
  }

  /**
   * Retries a caret read or the legacy Open. After three failures it asks the musician.
   * Mutations use the keyed submission path above.
   */
  async #reach<T>(call: () => Promise<T>, current = () => true): Promise<T | null> {
    do {
      for (let attempt = 0; attempt < 3 && current(); attempt += 1) {
        try {
          const result = await call();
          return current() ? result : null;
        } catch (error) {
          if (!current()) return null;
          if (error instanceof Error && "reason" in error) throw error;
        }
      }
      if (!current()) return null;
      if (!this.#state) throw new Error("No answer came.");
    } while (
      (await this.#ask({
        kind: "lost",
        message: "No answer came. Press Enter to try again, or Escape to leave it.",
      })) !== null
    );
    return null;
  }

  /** Instrument history leaves this time position intact, even if Rust followed an earlier changed note. */
  async #followRestoredVoice(before: Page, current: Page, request: PageRequest): Promise<Page> {
    const slot = restoredEmptyVoice(before, current);
    const point = current.stops[current.caret];
    if (
      !slot ||
      !point ||
      before.staff !== current.staff ||
      slot.staff !== current.staff ||
      slot.voice === current.voice
    )
      return current;
    const wanted = {
      ...request,
      ...slot,
      first: current.score.measures[0]?.number ?? 1,
      caret: { measure: point.measure, onset: point.onset },
    };
    try {
      const page = await withinProjectWait(() => this.#port.read(current.score.session, wanted), "No score page came.");
      if (
        this.#state?.page !== before ||
        page?.project?.id !== current.project?.id ||
        !navigationPage(page, current, slot.staff, slot.voice, point, point.onset, request.step)
      )
        return current;
      return { ...current, ...slot, stops: page.stops, caret: page.caret };
    } catch {
      return current;
    }
  }

  async #retainRetuneCaret(before: EditorState, projected: Page, request: PageRequest): Promise<Page> {
    const original = currentStop(before);
    const isOriginal = (stop: CaretStop | undefined) =>
      !!stop && sameBar(stop, original) && stop.onset === original.onset;
    const caret = projected.stops.findIndex(isOriginal);
    if (caret >= 0) return caret === projected.caret ? projected : { ...projected, caret };
    if (this.#opening || this.#state?.page !== before.page) return projected;

    const { session, revision } = projected.score;
    const restored = await withinProjectWait(() => this.#port.read(session, request), "No score page came.").catch(
      () => undefined,
    );
    return !this.#opening &&
      this.#state?.page === before.page &&
      verifiedPage(restored, session, revision) &&
      restored.project?.id === projected.project?.id &&
      restored.score.revision === revision &&
      repeatWindowsAgree(projected.score, restored.score) &&
      restored.lastOperation === projected.lastOperation &&
      restored.staff === projected.staff &&
      restored.voice === projected.voice &&
      activePart(restored)?.part === activePart(projected)?.part &&
      isOriginal(restored.stops[restored.caret])
      ? restored
      : projected;
  }

  #protectWaitingUndo(): void {
    this.#waitingUndo = { through: this.#lastGesture, operation: null };
  }

  /** Checks the original placement after Escape. Only a missing lane or measure permits another read target. */
  async #refresh(
    operation: string,
    before: EditorState,
    anchoredNote: Name | null,
    request: PageRequest,
    owner: symbol,
    transitionEdit: boolean,
    requireFence: () => boolean,
    authority: SubmissionAuthority,
  ): Promise<boolean> {
    const source = before.page;
    const { revision } = source.score;
    const waiting = this.#waitingUndo;
    const current = () => {
      const live = this.#state;
      return (
        this.#opening === 0 &&
        !this.#barOwnerRetired &&
        this.#inputOwner === owner &&
        live?.page === source &&
        sameDraftPlacement(before, live) &&
        live.range === before.range
      );
    };
    const page = await this.#readRecoveryPlacement(
      before,
      request,
      current,
      (error) => observeSubmissionAuthority(authority, error),
      undefined,
      (wanted) => this.#readCaretPage(source.score.session, wanted, "No score page came."),
    );
    if (!current()) return false;
    this.#assertSubmissionAuthority(authority);
    if (
      !page ||
      (requireFence() && page.score.revision === revision) ||
      (transitionEdit && !validTransitionProjection(page))
    )
      return false;
    const lostTone = anchoredNote !== null && lostNoteTarget(before, page, anchoredNote);
    // Publishing the new page fences writes admitted during the read too. Undo still uses the cutoff from Escape.
    const inputFence = lostTone ? { noteInputRevision: page.score.revision } : undefined;
    if (!this.#show(page, page.caret, inputFence)) return false;
    if (waiting && page.lastOperation === operation && page.score.revision === String(BigInt(revision) + 1n)) {
      this.#waitingUndo = { ...waiting, operation };
    } else if (anchoredNote === null && waiting && page.score.revision !== revision) {
      const { event } = currentStop(before);
      if (!hasTarget(currentCell(this.#now()), before.selected, event)) this.#lostTargetThrough = waiting.through;
    }
    this.#select(lostTone ? undefined : before.selected);
    return true;
  }

  async #readRecoveryPlacement(
    before: EditorState,
    request: PageRequest,
    current: () => boolean,
    readError?: (error: unknown, wanted: PageRequest) => void,
    checkProjection?: (page: Page) => boolean,
    readPage = (wanted: PageRequest) =>
      withinProjectWait(() => this.#port.read(before.page.score.session, wanted), "No score page came."),
  ): Promise<Page | null> {
    const source = before.page;
    const position = currentStop(before);
    const row = source.score.parts.flatMap(({ staves }) => staves).findIndex(({ staff }) => staff === source.staff);
    const read = async (wanted: PageRequest): Promise<Page | "unknownName" | "unknownVoice" | null> => {
      if (!current()) return null;
      try {
        const page = await readPage(wanted);
        return current() && verifiedRecoveryPage(page, source, wanted, position, checkProjection) ? page : null;
      } catch (error) {
        if (!current()) return null;
        readError?.(error, wanted);
        return isMissingLane(error) ? error.reason : null;
      }
    };
    const readAt = async (wanted: PageRequest) => {
      const page = await read(wanted);
      return page === "unknownName" ? read({ ...wanted, caret: { number: position.number, onset: "first" } }) : page;
    };

    let page = await readAt(request);
    if (page === "unknownVoice" && request.voice !== 1) page = await readAt({ ...request, voice: 1 });
    if (typeof page === "string") {
      const fallback = await readAt({ ...request, staff: null, voice: 1 });
      if (!fallback || typeof fallback === "string") return null;
      const rows = fallback.score.parts.flatMap(({ staves }) => staves);
      page = fallback;
      const preferred = rows.find(({ staff }) => staff === source.staff) ?? rows[Math.min(row, rows.length - 1)];
      if (preferred && preferred.staff !== fallback.staff && staffVoices(preferred).includes(1)) {
        const placed = await readAt({ ...request, staff: preferred.staff, voice: 1 });
        if (placed && typeof placed !== "string") {
          // A competing edit can advance the document while the preferred row is being read.
          const compatible = sameAuthority(placed.score, fallback.score)
            ? placed.lastOperation === fallback.lastOperation &&
              repeatWindowsAgree(placed.score, fallback.score) &&
              sameBar(placed.stops[placed.caret], fallback.stops[fallback.caret] ?? position)
            : revisionAtLeast(placed.score.revision, fallback.score.revision);
          if (compatible) page = placed;
        }
      }
    }
    return page;
  }

  #readCaretPage(session: Name, request: PageRequest, timeout: string): Promise<Page> {
    if (this.#pendingCaretReads >= MAX_PENDING_BAR_ATTEMPTS)
      return Promise.reject(new Error("Previous caret reads are still pending."));
    this.#pendingCaretReads += 1;
    return withinProjectWait(async () => {
      try {
        return await this.#port.read(session, request);
      } finally {
        this.#pendingCaretReads -= 1;
      }
    }, timeout);
  }

  async #readProjection(caret: CaretRequest, bar?: number, staff?: Name): Promise<Page | null> {
    const source = this.#now();
    const before = source.page;
    const target = staff ?? before.staff;
    const request = {
      ...this.#request(caret, bar),
      staff: target,
      voice: voiceForStaff(before.score, target, before.voice),
    };
    const owner = this.#inputOwner;
    const activation = this.#documents?.activationOf(this);
    const current = () => {
      const live = this.#state;
      return (
        owner === this.#inputOwner &&
        live?.page === before &&
        sameDraftPlacement(source, live) &&
        this.#documents?.activationOf(this) === activation
      );
    };
    let attempts = 0;
    const page = await this.#reach(() => {
      attempts += 1;
      return this.#readCaretPage(before.score.session, request, "No caret page came.");
    }, current).catch((error: unknown) => {
      if (current()) {
        this.#lostMoves += 1;
        if (attempts === 1 && !staff && "number" in caret && definiteCaretRefusal(error)) {
          this.#lastRefusedCaretRead = this.#lostMoves;
        }
      }
      throw error;
    });
    if (
      !page ||
      !current() ||
      page.staff !== target ||
      page.voice !== request.voice ||
      page.score?.session !== before.score.session ||
      !validRepeatWindow(page.score) ||
      (sameAuthority(page.score, before.score) && !repeatWindowsAgree(before.score, page.score))
    )
      return null;
    if (staff && "measure" in caret) {
      if (bar === undefined) return null;
      const point = { measure: caret.measure, number: bar };
      const first = Math.min(request.first, Math.max(1, before.score.measureCount - request.count + 1));
      const local = first === before.score.measures[0]?.number;
      const valid = local
        ? navigationPage(page, before, target, request.voice, point, caret.onset, request.step)
        : overviewNavigationPage(page, before, { ...request, first }, point, [], caret.onset);
      if (!valid) return null;
      return {
        ...before,
        score: local ? before.score : page.score,
        staff: page.staff,
        voice: page.voice,
        stops: page.stops,
        caret: page.caret,
      };
    }
    try {
      if (
        !verifiedRecoveryPage(page, before, request, currentStop(source)) ||
        !verifiedRequestedWindow(page, request) ||
        // A deleted measure's display fallback cannot authorize queued note entry.
        ("measure" in caret && !page.score.measures.some(({ measure }) => measure === caret.measure)) ||
        (sameAuthority(page.score, before.score) &&
          !before.score.measures.every((known) =>
            page.score.measures.every(
              (bar) => (bar.number !== known.number && bar.measure !== known.measure) || sameBar(bar, known),
            ),
          ))
      )
        return null;
      return page;
    } catch {
      // Parsing malformed cell geometry also retires the move and its queued input.
      return null;
    }
  }

  async #read(caret: CaretRequest, bar?: number): Promise<boolean> {
    const source = this.#now();
    const activation = this.#documents?.activationOf(this);
    const page = await this.#readProjection(caret, bar);
    const live = this.#state;
    return (
      page !== null &&
      this.#documents?.activationOf(this) === activation &&
      live?.page === source.page &&
      sameDraftPlacement(source, live) &&
      this.#show(page)
    );
  }

  #canShow(page: Page): boolean {
    const before = this.#state?.page;
    if (!before) return false;
    const { score } = before;
    return (
      (!this.#documents || validDocumentPage(page)) &&
      validPageBassClaims(page) &&
      validScoreBends(page.score) &&
      validScoreFrettedTechniques(page.score) &&
      page.score.session === score.session &&
      revisionAtLeast(page.score.revision, score.revision) &&
      validRepeatWindow(page.score) &&
      (page.score.revision !== score.revision || repeatWindowsAgree(score, page.score)) &&
      (page.score === score || validRepeatTransitions(page.score)) &&
      (page.staff === before.staff || !!activePart(page)?.instrument)
    );
  }

  /** Only a page for the current session can replace it, and revisions never go backwards. */
  #show(
    page: Page,
    caret = page.caret,
    selection?: Partial<
      Pick<
        EditorState,
        | "range"
        | "barDecision"
        | "barNotice"
        | "noteInputRevision"
        | "selected"
        | "typed"
        | "problem"
        | "waiting"
        | "view"
        | "string"
        | "place"
      >
    >,
  ): boolean {
    const before = this.#now();
    if (!this.#canShow(page)) return false;
    // Only a checked beat extension supplies a beat range for its new projection.
    const retireBeats =
      before.range?.kind === "beats" && (before.page !== page || before.caret !== caret)
        ? { range: null, barNotice: null }
        : undefined;
    if (page.staff === before.page.staff) {
      const shown = { ...before, page, caret };
      const previous = currentBar(before);
      const point = page.stops[caret];
      const next = point && barIn(page.score, page.staff, point.measure);
      const changedContext =
        before.view === "staff" && next && (previous.clef !== next.clef || previous.writtenKey !== next.writtenKey);
      const place =
        next && (changedContext || changedActiveFrettedNeck(before.page, page)) && !selectedNote(shown)
          ? nearestPlace(next.ladder, before.place)
          : before.place;
      this.#update({ ...retireBeats, page, caret, place, ...selection });
    } else {
      const instrument = activePart(page)?.instrument;
      if (!instrument) return false;
      const fretted = instrument.kind === "fretted";
      const bar = currentBar({ ...before, page, caret });
      this.#update({
        ...retireBeats,
        page,
        caret,
        selected: null,
        view: fretted ? (isFretted(before) ? before.view : "tab") : "staff",
        string: fretted ? Math.min(before.string, instrument.strings.length) : 1,
        place: nearestPlace(bar.ladder, before.place),
        ...selection,
      });
    }
    return true;
  }

  #caretRequest(): CaretRequest {
    const { measure, onset } = currentStop(this.#now());
    return { measure, onset };
  }

  /** Asks for the bars on the screen, or for half a window more in the direction of `bar`. */
  #request(caret: CaretRequest, bar?: number): PageRequest {
    const { page, step } = this.#now();
    let first = page.score.measures[0]?.number ?? 1;
    if (bar !== undefined && bar < first) first = Math.max(1, bar - WINDOW / 2 + 1);
    if (bar !== undefined && bar >= first + WINDOW) first = bar - WINDOW / 2;
    return { first, count: WINDOW, step, staff: page.staff, voice: page.voice, caret };
  }
}

const sameAuthority = (left: Authority, right: Authority): boolean =>
  left.session === right.session && left.revision === right.revision;

const sameBar = (left: BarPoint | undefined, right: BarPoint): boolean =>
  left?.measure === right.measure && left.number === right.number;

const listedBar = (score: ScoreWindow, point: BarPoint): boolean =>
  score.measures.some((measure) => sameBar(measure, point));

const partForStaff = (score: ScoreWindow, name: Name) =>
  score.parts.find((part) => part.staves.some(({ staff }) => staff === name));

const activePart = (page: Page) => partForStaff(page.score, page.staff);

function usesEnharmonicStaffPlaces(page: Page): boolean {
  const instrument = activePart(page)?.instrument;
  return isStandardBass(instrument) || (instrument?.kind === "fretted" && instrument.electricGuitar === true);
}

/** Keep the empty caret inside the actual playable staff positions. */
function usesFrettedStaffBounds(page: Page): boolean {
  const instrument = activePart(page)?.instrument;
  return (
    usesEnharmonicStaffPlaces(page) ||
    (instrument?.kind === "fretted" && instrument.capo > 0 && !!guitarSetup(instrument))
  );
}

function changedActiveFrettedNeck(before: Page, after: Page): boolean {
  if (before.score.parts === after.score.parts) return false;
  const previous = activePart(before);
  const next = activePart(after);
  return previous?.part === next?.part && frettedNeckChanged(previous?.instrument, next?.instrument);
}

export function electricTuningTarget(state: EditorState) {
  const part = activePart(state.page);
  if (!part) return null;
  const instrument = editableElectricTuning(part.instrument);
  return instrument && { part: part.part, instrument };
}

export function capoTarget(state: EditorState) {
  const part = activePart(state.page);
  const instrument = guitarPartSetup(part);
  return part && instrument && voiceNumbers(state).includes(state.page.voice) ? { part: part.part, instrument } : null;
}

export function voiceNumbers(state: EditorState): readonly number[] {
  const { page } = state;
  return staffVoices(activePart(page)?.staves.find(({ staff }) => staff === page.staff));
}

export function guitarStructureSupported(state: EditorState): boolean {
  return (
    !state.page.score.nonlinearForm &&
    supportedFrettedScore(state.page.score) &&
    voiceNumbers(state).includes(state.page.voice)
  );
}

function orderedSlotsChanged(before: ScoreWindow, after: ScoreWindow): boolean {
  if (before.parts.length !== after.parts.length) return true;
  return before.parts.some((part, index) => {
    const next = after.parts[index];
    return (
      !next ||
      part.part !== next.part ||
      part.staves.length !== next.staves.length ||
      part.staves.some((staff, index) => {
        const target = next.staves[index];
        return !target || staff.staff !== target.staff || staffVoices(staff).join() !== staffVoices(target).join();
      })
    );
  });
}

const sameMeasureWindow = (left: readonly BarPoint[], right: readonly BarPoint[]): boolean =>
  left === right || (left.length === right.length && left.every((bar, i) => sameBar(right[i], bar)));

function matchesAdmittedWindow(admitted: AdmittedWindow, page: Page): boolean {
  const { score } = page;
  return (
    admitted.session === score.session &&
    admitted.part === activePart(page)?.part &&
    sameMeasureWindow(admitted.measures, score.measures)
  );
}

const mayBeSpacePlaceholder = (cell: Cell): boolean =>
  cell.kind === "space" && cell.value.base === "hundredTwentyEighth" && !cell.value.dots && !cell.value.tuplet;

/** Another voice can establish the actual end of a measure with an ambiguous terminal space. */
function projectedBarEnd(score: ScoreWindow, barIndex: number): Fraction | undefined {
  for (const { staves } of score.parts) {
    for (const { bars } of staves) {
      for (const { cells } of bars[barIndex]?.voices ?? []) {
        const last = cells.at(-1);
        if (last && !mayBeSpacePlaceholder(last)) return writtenEnd(fraction(last.onset), last.value);
      }
    }
  }
  return undefined;
}

// Match Rust's share: subtract before conversion. The common start denominator cancels in the ratio.
const cellDistance = (at: Fraction, start: Fraction): number => Number(compare(at, start)) / Number(at[1]);
const MAX_WITHIN = 1 - Number.EPSILON / 2;
// Allow rounding across the divisions and equivalent unreduced endpoints, on a normalized [0, 1) scale.
const WITHIN_TOLERANCE = 4 * Number.EPSILON;

/** Checks coverage and cell ownership without constructing a new grid of stops. */
function navigationStops(
  page: Page,
  score: ScoreWindow,
  staff: StaffView,
  step: WrittenValue,
  keep: Exact | null,
  editedEnd?: { readonly measure: Name; readonly length: Fraction },
): boolean {
  const [gridNumerator, gridDenominator] = writtenLength(step);
  const ceilGridIndex = ([at, unit]: Fraction) =>
    (at * gridDenominator + unit * gridNumerator - 1n) / (unit * gridNumerator);
  const keptMeasure = page.stops[page.caret]?.measure;
  let index = 0;
  for (const [barIndex, head] of score.measures.entries()) {
    const bar = staff.bars[barIndex];
    const cells = bar?.voices.find(({ voice }) => voice === page.voice)?.cells;
    if (bar?.measure !== head.measure || !cells?.length) return false;
    let previous: Fraction | null = null;
    for (const [cellIndex, cell] of cells.entries()) {
      const start = fraction(cell.onset);
      const next = cells[cellIndex + 1];
      const exactEnd = next
        ? fraction(next.onset)
        : editedEnd?.measure === head.measure
          ? editedEnd.length
          : mayBeSpacePlaceholder(cell)
            ? projectedBarEnd(score, barIndex)
            : writtenEnd(start, cell.value);
      // Rust can draw a shorter terminal fragment with an undotted 128th. The
      // displayed length bounds it when the voices give no exact endpoint.
      const end = exactEnd ?? writtenEnd(start, cell.value);
      const span = exactEnd && cellDistance(exactEnd, start);
      const event = cell.kind === "space" ? null : cell.event;
      const startsGap = cellIndex === 0 || cells[cellIndex - 1]?.kind !== "space";
      let sawStart = false;
      let gridStops = 0n;
      let previousWithin = 0;
      let stop = page.stops[index];
      while (stop && sameBar(stop, head) && stop.cell === cellIndex) {
        if (
          stop.event !== event ||
          !Number.isFinite(stop.within) ||
          stop.within < 0 ||
          stop.within >= 1 ||
          typeof stop.beat !== "string" ||
          typeof stop.onset !== "string" ||
          !EXACT_ONSET.test(stop.onset)
        )
          return false;
        const at = fraction(stop.onset);
        const fromStart = compare(at, start);
        if (fromStart < 0n || compare(at, end) >= 0n || (previous && compare(previous, at) >= 0n)) return false;
        if ((fromStart === 0n) !== (stop.within === 0)) return false;
        if (span === undefined) {
          if (stop.within < previousWithin) return false;
        } else {
          const within = Math.min(cellDistance(at, start) / span, MAX_WITHIN);
          if (Math.abs(stop.within - within) > WITHIN_TOLERANCE) return false;
        }
        if (fromStart === 0n) sawStart = true;
        if (event !== null) {
          if (fromStart !== 0n) return false;
        } else if ((at[0] * gridDenominator) % (at[1] * gridNumerator) === 0n) {
          gridStops += 1n;
        } else if (!(startsGap && fromStart === 0n) && !(stop.measure === keptMeasure && stop.onset === keep)) {
          return false;
        }
        previous = at;
        previousWithin = stop.within;
        index += 1;
        stop = page.stops[index];
      }
      if ((event !== null || startsGap) && !sawStart) return false;
      if (event === null && exactEnd && gridStops !== ceilGridIndex(end) - ceilGridIndex(start)) return false;
    }
  }
  return index === page.stops.length;
}

function navigationPage(
  page: Page,
  before: Page,
  staff: Name,
  voice: number,
  point: BarPoint,
  onset: Exact | null,
  step: WrittenValue,
): boolean {
  const { score } = before;
  const part = partForStaff(score, staff);
  const active = part?.staves.find((candidate) => candidate.staff === staff);
  if (
    !active ||
    !Array.isArray(page?.score?.measures) ||
    !Array.isArray(page.score?.parts) ||
    !sameAuthority(page.score, score) ||
    page.staff !== staff ||
    page.voice !== voice ||
    page.score.measureCount !== score.measureCount ||
    page.score.measures.length !== score.measures.length ||
    !score.measures.every((bar, i) => sameBar(page.score.measures[i], bar)) ||
    !validRepeatWindow(page.score) ||
    !repeatWindowsAgree(score, page.score) ||
    activePart(page)?.part !== part?.part ||
    !validRepeatTransitions(page.score)
  ) {
    return false;
  }
  return navigationPlacement(page, score, active, point, onset, step);
}

/** Check a projection of the same accepted score against its overview evidence. */
function overviewNavigationPage(
  page: Page,
  before: Page,
  request: PageRequest,
  point: BarPoint,
  summaries: readonly Overview[],
  onset: Exact | null,
): boolean {
  const score = page?.score;
  const source = before.score;
  if (
    !Array.isArray(score?.measures) ||
    !Array.isArray(score.parts) ||
    !sameAuthority(score, source) ||
    score.measureCount !== source.measureCount ||
    score.tieEditingUnavailable !== source.tieEditingUnavailable ||
    score.measures.length !== Math.min(request.count, source.measureCount) ||
    score.parts.length !== source.parts.length ||
    page.staff !== request.staff ||
    page.voice !== request.voice
  ) {
    return false;
  }
  const known = new Map(source.measures.map((bar, i) => [bar.measure, i]));
  const names = new Set<Name>();
  const previousFirst = source.measures[0]?.number ?? 1;
  for (const [i, head] of score.measures.entries()) {
    if (!head || head.number !== request.first + i || typeof head.measure !== "string" || !head.measure) return false;
    const matching = source.measures[head.number - previousFirst];
    const previousIndex = known.get(head.measure);
    if (
      names.has(head.measure) ||
      (matching &&
        (matching.measure !== head.measure ||
          matching.section !== head.section ||
          matching.actualLength !== head.actualLength ||
          JSON.stringify(matching.meter) !== JSON.stringify(head.meter))) ||
      (previousIndex !== undefined && source.measures[previousIndex]?.number !== head.number)
    ) {
      return false;
    }
    names.add(head.measure);
  }
  if (!validRepeatWindow(score) || !repeatWindowsAgree(source, score)) return false;
  const overlap: [BarView, BarView][] = [];
  for (const [index, part] of source.parts.entries()) {
    const received = score.parts[index];
    if (
      received?.part !== part.part ||
      JSON.stringify(received.instrument) !== JSON.stringify(part.instrument) ||
      !Array.isArray(received.staves) ||
      received.staves.length !== part.staves.length
    ) {
      return false;
    }
    for (const [index, staff] of part.staves.entries()) {
      const projected: StaffView | undefined = received.staves[index];
      if (
        projected?.staff !== staff.staff ||
        !Array.isArray(projected.bars) ||
        projected.bars.length !== score.measures.length
      ) {
        return false;
      }
      const voices = staff.bars[0]?.voices;
      if (!voices) return false;
      for (const [i, bar] of projected.bars.entries()) {
        const head = score.measures[i];
        if (
          !bar ||
          !head ||
          bar.measure !== head.measure ||
          !Array.isArray(bar.ladder) ||
          !Array.isArray(bar.voices) ||
          bar.voices.length !== voices.length ||
          !voices.every(({ voice }) => {
            const slot = bar.voices.find((candidate: BarView["voices"][number]) => candidate?.voice === voice);
            return Array.isArray(slot?.cells) && slot.cells.length > 0;
          })
        ) {
          return false;
        }
        const old = staff.bars[head.number - previousFirst];
        if (old && !sameBarVoices(old, bar)) overlap.push([old, bar]);
      }
    }
  }
  if (!validTransitionProjection(before) || !validTransitionProjection(page)) return false;
  if (overlap.length) {
    const previousBar = comparableTransitionBars(source);
    const currentBar = comparableTransitionBars(score);
    if (overlap.some(([left, right]) => previousBar(left) !== currentBar(right))) return false;
  }
  const active = activePart(page)?.staves.find(({ staff }) => staff === page.staff);
  return (
    !!active &&
    summaries.every((summary) => overviewAgreesWithPage(summary, score)) &&
    navigationPlacement(page, score, active, point, onset, request.step)
  );
}

function sameBarVoices(left: BarView, right: BarView): boolean {
  const inVoiceOrder = (bar: BarView) => ({ ...bar, voices: [...bar.voices].sort((a, b) => a.voice - b.voice) });
  return JSON.stringify(inVoiceOrder(left)) === JSON.stringify(inVoiceOrder(right));
}

function navigationPlacement(
  page: Page,
  score: ScoreWindow,
  staff: StaffView,
  point: BarPoint,
  onset: Exact | null,
  step: WrittenValue,
  edge: "first" | "last" = "first",
): boolean {
  const placed = page?.stops?.[page.caret];
  if (
    !placed ||
    !Array.isArray(page.stops) ||
    !Number.isSafeInteger(page.caret) ||
    !sameBar(placed, point) ||
    !navigationStops(page, score, staff, step, onset)
  ) {
    return false;
  }
  if (onset === null) {
    if (edge === "last") return page.caret === page.stops.findLastIndex((stop) => sameBar(stop, point));
    return placed.onset === "0" && page.caret === page.stops.findIndex((stop) => sameBar(stop, point));
  }

  // The host inserts an exact stop in a gap. In an event it selects the last
  // projected stop at or before the requested onset.
  const wanted = fraction(onset);
  const found = page.stops.findLastIndex((stop) => sameBar(stop, point) && compare(fraction(stop.onset), wanted) <= 0n);
  return found === page.caret && (placed.event !== null || placed.onset === onset);
}

export function barTarget(state: EditorState): BarTarget | null {
  if (state.range?.kind === "beats") return null;
  const { session, revision } = state.page.score;
  const range = state.range ?? null;
  const stop = currentStop(state);
  const { anchor, focus } = range ?? { anchor: stop, focus: stop };
  const [first, last] = anchor.number <= focus.number ? [anchor, focus] : [focus, anchor];
  const from = Object.freeze({ measure: first.measure, number: first.number });
  const to = Object.freeze({ measure: last.measure, number: last.number });
  return Object.freeze({ session, revision, range, from, to });
}

function sameBarTarget(state: EditorState, target: BarTarget): boolean {
  const current = barTarget(state);
  return (
    current !== null &&
    sameAuthority(current, target) &&
    current.range === target.range &&
    sameBar(current.from, target.from) &&
    sameBar(current.to, target.to)
  );
}

const barCount = ({ from, to }: BarTarget): number => to.number - from.number + 1;
const barQuantity = (count: number): string => `${count} ${count === 1 ? "bar" : "bars"}`;

export function revisionAtLeast(value: string, before: string): boolean {
  return typeof value === "string" && /^(0|[1-9]\d{0,19})$/.test(value) && BigInt(value) >= BigInt(before);
}

function sectionHead(score: ScoreWindow, point: BarPoint) {
  if (
    !point ||
    typeof point.measure !== "string" ||
    !point.measure ||
    !Number.isSafeInteger(point.number) ||
    point.number < 1 ||
    point.number > score.measureCount
  )
    return undefined;
  return score.measures.find((measure) => sameBar(measure, point));
}

function sameSectionStop(stop: CaretStop, origin: CaretStop): boolean {
  return (
    sameBar(stop, origin) &&
    stop.onset === origin.onset &&
    stop.event === origin.event &&
    stop.cell === origin.cell &&
    stop.within === origin.within &&
    stop.beat === origin.beat
  );
}

function repeatTarget(state: EditorState): MeasureHead | null {
  const { page } = state;
  if (page.score.repeatEditing !== true || state.range) return null;
  return sectionHead(page.score, currentStop(state)) ?? null;
}

function barContextTarget(state: EditorState, kind?: BarContextKind) {
  const { page } = state;
  if (page.score.nonlinearForm) return null;
  const point = currentStop(state);
  const head = sectionHead(page.score, point);
  const part = activePart(page);
  const bar = part?.staves
    .find(({ staff }) => staff === page.staff)
    ?.bars.find(({ measure }) => measure === point.measure);
  return part && head && bar && validBarContextFields(bar, head, part.instrument) && barContextEligible(bar, head, kind)
    ? { bar, head }
    : null;
}

function matchesSectionDraft(state: EditorState, basis: SectionDraft): boolean {
  const head = sectionHead(state.page.score, basis.at);
  const { origin } = basis;
  return (
    !state.range &&
    !!head &&
    (head.section ?? "") === basis.label &&
    state.page.staff === origin.page.staff &&
    state.page.voice === origin.page.voice &&
    sameSectionStop(currentStop(state), origin.stop) &&
    state.view === origin.view &&
    state.string === origin.string &&
    state.place === origin.place &&
    state.selected === origin.selected
  );
}

function frozenRequest(request: PageRequest): PageRequest {
  const { step, caret } = request;
  return Object.freeze({
    ...request,
    step: Object.freeze({ ...step, tuplet: step.tuplet && Object.freeze({ ...step.tuplet }) }),
    caret: caret && Object.freeze({ ...caret }),
  });
}

function sameDraftPlacement(original: EditorState, state: EditorState): boolean {
  return (
    original.page.staff === state.page.staff &&
    original.page.voice === state.page.voice &&
    sameSectionStop(currentStop(original), currentStop(state)) &&
    original.view === state.view &&
    original.string === state.string &&
    original.place === state.place &&
    original.selected === state.selected
  );
}

function matchesTuningDraft(state: EditorState, basis: TuningDraft): boolean {
  const target = basis.mode === "capo" ? capoTarget(state) : electricTuningTarget(state);
  return (
    target?.part === basis.part &&
    target.instrument.highestFret === basis.highestFret &&
    target.instrument.capo === basis.capo &&
    sameTuning(
      target.instrument.strings.map(({ open }) => open),
      basis.tuning,
    )
  );
}

function sameSetupProposal(edit: SetupEdit, other: SetupEdit): boolean {
  if (edit.part !== other.part || edit.preserve !== other.preserve || edit.do !== other.do) return false;
  return edit.do === "setCapo"
    ? other.do === "setCapo" && edit.capo === other.capo
    : other.do === "retuneElectric" && sameTuning(edit.tuning, other.tuning);
}

function matchesRetuneChoices(edit: SetupEdit, fingering: DialogDraftState["fingering"]): boolean {
  if (!fingering || !sameSetupProposal(edit, fingering.edit)) return edit.choices.length === 0;
  return (
    edit.choices.length === fingering.decisions.length &&
    fingering.decisions.every(({ note, stops }, index) => {
      const choice = edit.choices[index];
      return choice?.note === note && stops.some(({ string }) => string === choice.string);
    })
  );
}

function setupAfter(edit: SetupEdit, source: Page) {
  const old = activePart(source)?.instrument;
  if (old?.kind !== "fretted") return null;
  const capo = edit.do === "setCapo" ? edit.capo : old.capo;
  const highestFret = edit.do === "setCapo" ? old.highestFret : ELECTRIC_HIGHEST_FRET;
  const strings =
    edit.do === "setCapo"
      ? old.strings
      : edit.tuning.map((open, index) => ({
          string: index + 1,
          open,
          midi: pitchMidi(open),
        }));
  return { ...old, capo, highestFret, strings };
}

function verifiedRetuneDecisions(decisions: readonly RetuneDecision[] | undefined, edit: SetupEdit, source: Page) {
  const target = setupAfter(edit, source);
  if (
    !target ||
    edit.preserve !== "pitches" ||
    !Array.isArray(decisions) ||
    !decisions.length ||
    decisions.length > MAX_RETUNE_CHOICES
  )
    return null;
  const notes = new Set<Name>(edit.choices.map(({ note }) => note));
  const limit = target.highestFret - target.capo;
  const fretFor = (string: number, midi: number) => {
    const open = target.strings[string - 1];
    return open ? midi - open.midi - target.capo : NaN;
  };
  for (const decision of decisions) {
    if (
      !decision ||
      typeof decision.note !== "string" ||
      !decision.note ||
      notes.has(decision.note) ||
      !Number.isSafeInteger(decision.bar) ||
      decision.bar < 1 ||
      decision.bar > source.score.measureCount ||
      typeof decision.onset !== "string" ||
      !EXACT_ONSET.test(decision.onset) ||
      !Number.isInteger(decision.string) ||
      decision.string < 1 ||
      decision.string > target.strings.length ||
      !validPitch(decision.pitch, "sounding") ||
      !Array.isArray(decision.stops) ||
      !decision.stops.length ||
      decision.stops.length >= target.strings.length
    )
      return null;
    notes.add(decision.note);
    const midi = pitchMidi(decision.pitch);
    const original = fretFor(decision.string, midi);
    if (original >= 0 && original <= limit) return null;
    const strings = new Set([decision.string]);
    for (const stop of decision.stops) {
      if (
        !stop ||
        !Number.isInteger(stop.string) ||
        strings.has(stop.string) ||
        !Number.isInteger(stop.fret) ||
        stop.fret < 0 ||
        stop.fret > limit ||
        stop.fret !== fretFor(stop.string, midi)
      )
        return null;
      strings.add(stop.string);
    }
  }
  // Ordinary visible notes can corroborate an offer. The Rust host also owns off-window and grace notes.
  for (const part of source.score.parts) {
    for (const staff of part.staves) {
      for (const [index, bar] of staff.bars.entries()) {
        for (const { cells } of bar.voices) {
          for (const cell of cells) {
            if (cell.kind !== "notes") continue;
            for (const note of cell.notes) {
              if (!notes.has(note.note)) continue;
              const decision = decisions.find((entry) => entry.note === note.note);
              if (
                decision &&
                (part.part !== edit.part ||
                  note.stop?.string !== decision.string ||
                  note.midi !== pitchMidi(decision.pitch) ||
                  cell.onset !== decision.onset ||
                  source.score.measures[index]?.number !== decision.bar)
              )
                return null;
            }
          }
        }
      }
    }
  }
  return Object.freeze(
    decisions.map((decision: RetuneDecision) =>
      Object.freeze({
        ...decision,
        pitch: Object.freeze({ ...decision.pitch }),
        stops: Object.freeze(decision.stops.map((stop) => Object.freeze({ ...stop }))),
      }),
    ),
  );
}

function verifiedDialogProjection({ origin, intent, request }: DialogSubmission, page: Page): boolean {
  if (!verifiedPage(page, intent.session, intent.expected)) return false;
  if (!origin) return true;
  const source = origin.page;
  // Keep the all-document authority separate from whether it can show this command's result.
  if (
    page.tabbed !== source.tabbed ||
    page.project?.id !== source.project?.id ||
    (page.tabbed && !validDocumentPage(page))
  )
    return false;
  const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
  if (isCheckedBarEdit(edit)) return validProjectedPage(page);
  if (intent.action.do === "addGuitar" && intent.action.preset === "bass4" && !validProjectedPage(page)) return false;
  if (!partTopology(page.score)) return false;
  const staff = activePart(page)?.staves.find(({ staff }) => staff === page.staff);
  const stop = page.stops[page.caret];
  return (
    !!staff &&
    !!stop &&
    staffVoices(staff).includes(page.voice) &&
    EXACT_ONSET.test(stop.onset) &&
    navigationPlacement(page, page.score, staff, stop, stop.onset, request.step)
  );
}

function matchesSetupProjection(edit: SetupEdit, before: Page, after: Page): boolean {
  const setup = setupAfter(edit, before);
  const source = partTopology(before.score);
  const target = partTopology(after.score);
  if (
    !source ||
    !target ||
    !setup ||
    source.length !== target.length ||
    activePart(after)?.part !== edit.part ||
    before.staff !== after.staff ||
    before.voice !== after.voice
  )
    return false;
  return source.every((part, index) => {
    const received = target[index];
    const expected = part.part === edit.part ? { ...part, instrument: setup } : part;
    return !!received && samePartTopology(expected, received);
  });
}

/** Structure and setup can change which bars need their actual length projected. */
function matchesDialogMeasureGrid(before: Page, after: Page): boolean {
  const { measures, measureCount } = before.score;
  if (
    measureCount !== after.score.measureCount ||
    measures.length !== after.score.measures.length ||
    !validTransitionProjection(before) ||
    !validTransitionProjection(after)
  )
    return false;
  return after.score.measures.every(({ actualLength, ...head }, index) => {
    const previous = measures[index];
    if (!previous) return false;
    const { actualLength: priorLength, ...priorHead } = previous;
    return (
      (actualLength === undefined || priorLength === undefined || actualLength === priorLength) &&
      JSON.stringify(head) === JSON.stringify(priorHead)
    );
  });
}

function verifiedBarBeats(page: Page): boolean {
  const { measures } = page.score;
  const first = measures[0]?.number;
  return (
    first !== undefined &&
    page.stops.every((stop) => {
      const head = measures[stop.number - first];
      return !!head && agreesWithBarBeat(stop, head.meter);
    })
  );
}

function preserveBarContextDirty(page: Page, keepDirty: boolean): Page {
  return keepDirty && page.project?.dirty === false ? { ...page, project: { ...page.project, dirty: true } } : page;
}

function matchesDialogEdit(
  submission: DialogSubmission,
  page: Page,
  checkedClipboard = false,
  landing: "result" | "original" = "result",
): boolean {
  const { intent, request, sectionOrigin, origin } = submission;
  const action = intent.action;
  if (origin) {
    if (
      !verifiedDialogProjection(submission, page) ||
      page.lastOperation !== intent.operation ||
      page.score.revision !== String(BigInt(intent.expected) + 1n) ||
      !page.canUndo ||
      page.canRedo
    )
      return false;
    const staff = activePart(page)?.staves.find(({ staff }) => staff === page.staff);
    const point = currentStop(origin);
    const edit = action.do === "edit" ? action.edits[0] : undefined;
    if (isBarContextEdit(edit)) {
      const length = meterEnd(edit);
      return (
        !!staff &&
        matchesBarContextProjection(origin.page, page, edit, checkedClipboard) &&
        matchesBarContextCaret(page, point, edit) &&
        navigationStops(
          page,
          page.score,
          staff,
          request.step,
          point.onset,
          length && { measure: edit.at.measure, length },
        ) &&
        verifiedBarBeats(page)
      );
    }
    if (!matchesDialogMeasureGrid(origin.page, page)) return false;
    if (!staff || !navigationPlacement(page, page.score, staff, point, point.onset, request.step)) return false;
    if (action.do !== "edit") {
      return (
        matchesStructure(action, origin.page, page, landing === "result") &&
        (action.do !== "addGuitar" || action.preset !== "bass4" || unchangedPartsWithCompleteBass(origin.page, page))
      );
    }
    if (isRepeatEdit(edit)) {
      const stop = page.stops[page.caret];
      return (
        !!stop &&
        sameSectionStop(stop, point) &&
        verifiedRequestedWindow(page, request) &&
        verifiedBarBeats(page) &&
        matchesRepeatProjection(origin.page, page, edit, checkedClipboard)
      );
    }
    if (edit?.do === "setBend") {
      const stop = page.stops[page.caret];
      return (
        !!stop &&
        page.staff === origin.page.staff &&
        page.voice === origin.page.voice &&
        sameSectionStop(stop, point) &&
        matchesBendProjection(origin.page.score, page.score, edit.note, edit.bend)
      );
    }
    return (edit?.do === "retuneElectric" || edit?.do === "setCapo") && matchesSetupProjection(edit, origin.page, page);
  }
  if (action.do !== "edit") return false;
  const [edit] = action.edits;
  if (edit.do === "setSongMetadata") {
    const values = page.songMetadata;
    return !!values && values.title === edit.title && values.artist === edit.artist && values.author === edit.author;
  }

  const stop = page.stops[page.caret];
  const caret = request.caret;
  if (
    page.score.revision !== String(BigInt(intent.expected) + 1n) ||
    page.staff !== request.staff ||
    page.voice !== request.voice ||
    !stop ||
    !caret ||
    !("measure" in caret) ||
    stop.measure !== caret.measure ||
    stop.onset !== caret.onset
  )
    return false;

  if (edit.do === "setSection") {
    if (!sectionOrigin || !sameSectionStop(stop, sectionOrigin.stop)) return false;
    const { score } = page;
    const original = sectionOrigin.page.score;
    const head = sectionHead(score, edit.at);
    // Rust projects section labels in the measure heads and keeps the ordered parts unchanged.
    if (
      !head ||
      head.section !== (edit.label || undefined) ||
      score.measureCount !== original.measureCount ||
      score.measures.length !== original.measures.length ||
      JSON.stringify(score.parts) !== JSON.stringify(original.parts)
    )
      return false;
    if (sectionOrigin.selected !== null) {
      const cell = cellIn(score, page.staff, page.voice, stop.measure, stop.cell);
      if (cell?.kind !== "notes" || !cell.notes.some(({ note }) => note === sectionOrigin.selected)) return false;
    }
    return score.measures.every((bar, index) => {
      const before = original.measures[index];
      return (
        !!before &&
        sameBar(bar, before) &&
        bar.meter?.beats === before.meter?.beats &&
        bar.meter?.unit === before.meter?.unit &&
        bar.actualLength === before.actualLength &&
        (bar === head || bar.section === before.section)
      );
    });
  }

  return false;
}

function isCheckedBarEdit(edit: Edit | undefined): edit is BarContextEdit | RepeatSectionEdit {
  return isBarContextEdit(edit) || isRepeatEdit(edit);
}

function unchangedPartsWithCompleteBass(before: Page, after: Page): boolean {
  const staff = after.score.parts.at(-1)?.staves[0];
  if (!staff) return false;
  return (
    before.score.parts.every(({ staves }, index) => {
      const current = after.score.parts[index]?.staves;
      return JSON.stringify(staves) === JSON.stringify(current);
    }) &&
    staff.bars.every((bar, index) => {
      const last = bar.voices[0]?.cells.at(-1);
      if (!last) return false;
      const originalEnd = projectedBarEnd(before.score, index);
      return !originalEnd || compare(writtenEnd(fraction(last.onset), last.value), originalEnd) === 0n;
    })
  );
}

function verifiedInPlaceEditReceipt(intent: Intent, reply: Reply): reply is Extract<Reply, { result: "done" }> {
  return (
    reply?.result === "done" &&
    reply.operation === intent.operation &&
    reply.revision === String(BigInt(intent.expected) + 1n) &&
    reply.change?.kind === "edited" &&
    validProjectedTransaction(intent.session, reply.change.transaction) &&
    Array.isArray(reply.change.notes) &&
    reply.change.notes.length === 0 &&
    Array.isArray(reply.change.events) &&
    reply.change.events.length === 0
  );
}

/** Validates the receipt independently of whether it arrived within the reply deadline. */
function dialogEditAnswer(
  submission: DialogSubmission,
  { reply, page, beatClipboard }: Submitted,
  conflict: TextEditResult,
): TuningEditResult | null {
  const { intent, origin } = submission;
  if (!reply || !verifiedDialogProjection(submission, page)) return null;
  const edit = intent.action.do === "edit" ? intent.action.edits[0] : null;
  const assessedEdit = edit ?? undefined;
  const repeat = isRepeatEdit(assessedEdit);
  const checkedBar = isCheckedBarEdit(assessedEdit);
  const bassAdd = intent.action.do === "addGuitar" && intent.action.preset === "bass4";
  if (repeat && beatClipboard != null) return null;
  const verifiedPlacement = () =>
    !!origin &&
    verifiedRecoveryPage(page, origin.page, submission.request, currentStop(origin), validProjectedPage) &&
    (!repeat || verifiedRequestedWindow(page, submission.request)) &&
    verifiedBarBeats(page);
  const ownSection = submission.sectionOrigin && page.lastOperation === intent.operation;
  const keepsOriginalBassAddLane = () =>
    !bassAdd || !origin || !hasWrittenLane(page, origin.page) || verifiedPlacement();
  if (ownSection && reply.result !== "done") return null;

  if (
    reply.result === "done" &&
    reply.operation === intent.operation &&
    revisionAtLeast(page.score.revision, reply.revision)
  ) {
    const unchanged = reply.change?.kind === "unchanged";
    const expected = unchanged ? intent.expected : String(BigInt(intent.expected) + 1n);
    if (reply.revision !== expected || (!unchanged && reply.change?.kind !== "edited")) return null;
    if (checkedBar && !verifiedInPlaceEditReceipt(intent, reply)) return null;
    if (bassAdd && !verifiedInPlaceEditReceipt(intent, reply)) return null;
    if (
      origin &&
      !checkedBar &&
      (reply.change.kind !== "edited" ||
        typeof reply.change.transaction !== "string" ||
        !reply.change.transaction ||
        !Array.isArray(reply.change.notes) ||
        reply.change.notes.length ||
        !Array.isArray(reply.change.events) ||
        reply.change.events.length)
    )
      return null;
    if (reply.revision !== page.score.revision) {
      if (ownSection || (origin && page.lastOperation === intent.operation)) return null;
      if (!keepsOriginalBassAddLane()) return null;
      if (
        checkedBar &&
        (!verifiedPlacement() ||
          !verifiedRequestedWindow(page, submission.request) ||
          BigInt(page.score.revision) > 18446744073709551615n ||
          typeof page.lastOperation !== "string" ||
          !/^(?!0{32})[0-9a-f]{32}$/u.test(page.lastOperation) ||
          (page.project && typeof page.project.dirty !== "boolean"))
      )
        return null;
      return conflict;
    }
    if (!matchesDialogEdit(submission, page)) return null;
    if (!unchanged && page.lastOperation !== intent.operation) return null;
    return { kind: "applied" };
  }
  if (reply.result === "stale" && reply.current === page.score.revision && reply.current !== intent.expected)
    return (origin && page.lastOperation === intent.operation) ||
      (checkedBar && !verifiedPlacement()) ||
      !keepsOriginalBassAddLane()
      ? null
      : conflict;
  if (
    reply.result === "refused" &&
    typeof reply.refusal?.message === "string" &&
    page.score.revision === intent.expected
  ) {
    if (
      origin &&
      (page.lastOperation !== origin.page.lastOperation ||
        page.staff !== origin.page.staff ||
        page.voice !== origin.page.voice ||
        JSON.stringify(page.score) !== JSON.stringify(origin.page.score) ||
        page.canUndo !== origin.page.canUndo ||
        page.canRedo !== origin.page.canRedo)
    )
      return null;
    const { refusal } = reply;
    if (
      checkedBar &&
      (!origin ||
        !verifiedPlacement() ||
        page.stops[page.caret]?.event !== currentStop(origin).event ||
        !sameBarClipboard(page.clipboard, origin.page.clipboard) ||
        JSON.stringify(page.project) !== JSON.stringify(origin.page.project) ||
        JSON.stringify(page.songMetadata) !== JSON.stringify(origin.page.songMetadata) ||
        (!origin.page.project && page.scratchDirty !== origin.page.scratchDirty) ||
        page.constantQuarterTempo !== origin.page.constantQuarterTempo)
    )
      return null;
    if (origin && (edit?.do === "retuneElectric" || edit?.do === "setCapo") && refusal.reason === "retuneChoices") {
      const decisions =
        Array.isArray(refusal.choices) &&
        refusal.choices.length === 0 &&
        verifiedRetuneDecisions(refusal.retuneChoices, edit, origin.page);
      return decisions
        ? { kind: "refused", message: refusal.message, retuneChoices: decisions }
        : { kind: "refused", message: "The score returned invalid or too many fingering choices." };
    }
    if (origin && (typeof refusal.reason !== "string" || !Array.isArray(refusal.choices))) return null;
    return { kind: "refused", message: refusal.message };
  }
  return null;
}

function isMissingLane(error: unknown): error is CallError & { reason: "unknownName" | "unknownVoice" } {
  return error instanceof CallError && (error.reason === "unknownName" || error.reason === "unknownVoice");
}

function isDialogEditAuthorityError(error: unknown): error is CallError {
  return (
    error instanceof CallError &&
    (error.reason === "projectUncertain" || error.reason === "closedSession" || error.reason === "sessionUnavailable")
  );
}

/** Transport callbacks can retain one verified answer. Only the editor queue may act on it. */
function rememberDialogAnswer(
  submission: DialogSubmission,
  answer: Submitted | CallError,
  conflict: TextEditResult,
): void {
  const previous = submission.answer;
  if (answer instanceof CallError) {
    // A receipt cannot restore authority. Keep the storage recovery path if the session also closes.
    if (!(previous instanceof CallError) || previous.reason !== "projectUncertain") submission.answer = answer;
    return;
  }
  if (previous instanceof CallError) return;
  try {
    const { intent, origin } = submission;
    const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
    const boundReceipt =
      !isRepeatEdit(edit) ||
      (answer.page?.score?.session === intent.session &&
        answer.page.tabbed === origin?.page.tabbed &&
        answer.page.project?.id === origin?.page.project?.id &&
        answer.beatClipboard == null);
    if (boundReceipt && isCheckedBarEdit(edit) && verifiedInPlaceEditReceipt(intent, answer.reply))
      submission.checkedBarReceipt = answer.reply;
    if (!dialogEditAnswer(submission, answer, conflict)) return;
    const rank = { refused: 0, stale: 1, done: 2 };
    if (
      !previous ||
      rank[answer.reply.result] > rank[previous.reply.result] ||
      (rank[answer.reply.result] === rank[previous.reply.result] &&
        revisionAtLeast(answer.page.score.revision, previous.page.score.revision))
    )
      submission.answer = answer;
  } catch {
    // A malformed nested projection supplies no evidence for the original intent.
  }
}

export function openingPage(): PageRequest {
  return { first: 1, count: WINDOW, step: QUARTER, staff: null, voice: 1, caret: null };
}

/** Only the initial example request must identify the complete, untouched bass score. */
export function confirmsBassOpening(page: Page | undefined): boolean {
  const session = page?.score?.session;
  if (!session || !verifiedPageEnvelope(page, session, "0") || !validProjectedPage(page)) return false;
  const { score } = page;
  const staff = initialBassStaff(score.parts[0]);
  return (
    !!staff &&
    score.parts.length === 1 &&
    score.revision === "0" &&
    score.measureCount === 8 &&
    score.measures.length === 8 &&
    score.measures.every(
      ({ number, meter, section, actualLength }, index) =>
        number === index + 1 &&
        meter?.beats === 4 &&
        meter.unit === 4 &&
        section === undefined &&
        actualLength === undefined,
    ) &&
    !score.nonlinearForm &&
    !page.project &&
    !page.clipboard &&
    !page.scratchDirty &&
    page.lastOperation === null &&
    !page.canUndo &&
    !page.canRedo &&
    page.constantQuarterTempo === "120" &&
    (!page.songMetadata || Object.values(page.songMetadata).every((value) => value === "")) &&
    page.staff === staff.staff &&
    page.voice === 1 &&
    page.caret === 0 &&
    staff.bars.every((bar) => {
      const cells = bar.voices[0]?.cells;
      return (
        cells?.length === 4 && cells.every(({ onset, value }, index) => onset === String(index) && isQuarter(value))
      );
    }) &&
    navigationStops(page, score, staff, QUARTER, null) &&
    verifiedBarBeats(page)
  );
}

function isQuarter({ base, dots, tuplet }: WrittenValue): boolean {
  return base === "quarter" && dots === 0 && tuplet === null;
}

/** Checks the document envelope. The receiving operation validates its score projection before using it. */
export function validDocumentPage(page: Page | undefined): page is Page {
  const session = page?.score?.session;
  return (
    !!session &&
    page.tabbed === true &&
    typeof page.scratchDirty === "boolean" &&
    verifiedPageEnvelope(page, session, "0")
  );
}

function verifiedPage(page: Page | undefined, session: Name, revision: string): page is Page {
  return (
    verifiedPageEnvelope(page, session, revision) &&
    validPageBassClaims(page) &&
    validScoreBends(page.score) &&
    validScoreFrettedTechniques(page.score) &&
    validRepeatWindow(page.score)
  );
}

function validPageBassClaims(page: Page): boolean {
  const { score } = page;
  return (
    validBassClaims(score) &&
    (!score.parts.some(({ instrument }) => isStandardBass(instrument)) || validProjectedPage(page))
  );
}

function verifiedPageEnvelope(page: Page | undefined, session: Name, revision: string): page is Page {
  const stop = page?.stops?.[page.caret];
  const clipboard = page?.clipboard;
  return (
    !!stop &&
    typeof stop.measure === "string" &&
    Number.isSafeInteger(stop.number) &&
    typeof stop.onset === "string" &&
    Array.isArray(page.stops) &&
    Number.isSafeInteger(page.caret) &&
    typeof page.staff === "string" &&
    Number.isSafeInteger(page.voice) &&
    typeof page.canUndo === "boolean" &&
    typeof page.canRedo === "boolean" &&
    (page.undoHistoryTruncated === undefined || page.undoHistoryTruncated === true) &&
    (page.lastOperation === null || typeof page.lastOperation === "string") &&
    page.score?.session === session &&
    revisionAtLeast(page.score.revision, revision) &&
    Array.isArray(page.score.measures) &&
    Array.isArray(page.score.parts) &&
    page.score.parts.length > 0 &&
    listedBar(page.score, stop) &&
    (clipboard == null ||
      (typeof clipboard.token === "string" &&
        /^[0-9a-f]{32}$/.test(clipboard.token) &&
        !/^0+$/.test(clipboard.token) &&
        Number.isSafeInteger(clipboard.count) &&
        clipboard.count >= 1 &&
        clipboard.count <= MAX_BAR_RANGE))
  );
}

function checkedTechniquePage({ before, request }: TechniqueSubmission, page: Page): boolean {
  return (
    verifiedRecoveryPage(page, before.page, request, currentStop(before), validTechniqueProjection) &&
    verifiedRequestedWindow(page, request)
  );
}

function validTechniqueProjection(page: Page): boolean {
  return validProjectedPage(page) && (!page.project || typeof page.project.dirty === "boolean");
}

function supersedesTechnique({ intent }: TechniqueSubmission, page: Page): boolean {
  return (
    page.lastOperation !== intent.operation &&
    page.score.revision !== intent.expected &&
    typeof page.lastOperation === "string" &&
    /^(?!0{32})[0-9a-f]{32}$/u.test(page.lastOperation)
  );
}

function sameTechniquePlace(before: EditorState, page: Page): boolean {
  const stop = page.stops[page.caret];
  return (
    !!stop &&
    page.staff === before.page.staff &&
    page.voice === before.page.voice &&
    activePart(page)?.part === activePart(before.page)?.part &&
    sameSectionStop(currentStop(before), stop)
  );
}

function unchangedTechniquePage(before: EditorState, page: Page): boolean {
  return (
    sameTechniquePlace(before, page) &&
    page.lastOperation === before.page.lastOperation &&
    page.canUndo === before.page.canUndo &&
    page.canRedo === before.page.canRedo &&
    JSON.stringify(page.score) === JSON.stringify(before.page.score)
  );
}

/** The written grid is stable. Only this tone's crossing offers can change the length projection. */
function matchesTechniqueMeasureGrid(before: Page, after: Page, edit: LocalTechniqueEdit): boolean {
  if (!matchesDialogMeasureGrid(before, after)) return false;
  const [offered, marked] = edit.enabled ? [before, after] : [after, before];
  const staff = activePart(offered)?.staves.find(({ staff }) => staff === offered.staff);
  if (!staff) return false;
  const cellsAt = (index: number) => staff.bars[index]?.voices.find(({ voice }) => voice === offered.voice)?.cells;

  return offered.score.measures.every(({ actualLength }, index) => {
    if (actualLength === marked.score.measures[index]?.actualLength) return true;
    if (actualLength === undefined) return false;
    const source = cellsAt(index)?.at(-1);
    if (source?.kind !== "notes") return false;
    const destination = cellsAt(index + 1)?.[0];
    const targets = destination?.kind === "notes" ? new Set(destination.notes.map(({ note }) => note)) : null;
    return source.notes.some(({ note, transitionCandidate: offer }) =>
      offer?.clipped === true
        ? note === edit.note
        : !!offer && (note === edit.note || offer.note === edit.note) && targets?.has(offer.note) === true,
    );
  });
}

/** Compare the window with the separately checked grid and this tone's edit and offers omitted. */
function techniqueContents(
  { revision: _revision, measures: _measures, parts, ...window }: ScoreWindow,
  edited: Name,
): string {
  const tone = ({
    articulation,
    harmonic,
    tieCandidate,
    transitionCandidate,
    tieMusicXmlIncomingLimited,
    tieMusicXmlOutgoingLimited,
    ...facts
  }: NoteView) =>
    facts.note === edited
      ? facts
      : {
          ...facts,
          articulation,
          harmonic,
          tieCandidate: tieCandidate === edited ? undefined : tieCandidate,
          transitionCandidate: transitionCandidate?.note === edited ? undefined : transitionCandidate,
        };
  return JSON.stringify({
    ...window,
    parts: parts.map(({ staves, ...part }) => ({
      ...part,
      staves: staves.map(({ bars, ...staff }) => ({
        ...staff,
        bars: bars.map(({ voices, ...bar }) => ({
          ...bar,
          voices: voices.map(({ cells, ...voice }) => ({
            ...voice,
            cells: cells.map((cell) => (cell.kind === "notes" ? { ...cell, notes: cell.notes.map(tone) } : cell)),
          })),
        })),
      })),
    })),
  });
}

function confirmsTechnique({ before, edit, intent }: TechniqueSubmission, page: Page): boolean {
  if (
    page.score.revision !== String(BigInt(intent.expected) + 1n) ||
    page.lastOperation !== intent.operation ||
    !page.canUndo ||
    page.canRedo ||
    !sameTechniquePlace(before, page)
  )
    return false;
  const { measure, cell } = currentStop(before);
  const attack = cellIn(page.score, page.staff, page.voice, measure, cell);
  const tone = attack?.kind === "notes" && attack.notes.find((note) => note.note === edit.note);
  return (
    !!tone &&
    tone.articulation === (edit.enabled ? edit.articulation : undefined) &&
    matchesTechniqueMeasureGrid(before.page, page, edit) &&
    techniqueContents(page.score, edit.note) === techniqueContents(before.page.score, edit.note)
  );
}

/** A recovery read may move only to the requested lane and Rust's resolved written position. */
function verifiedRecoveryPage(
  page: Page,
  before: Page,
  request: PageRequest,
  origin: CaretStop,
  checkProjection: (page: Page) => boolean = (page) => !!partTopology(page.score),
): boolean {
  const { session, revision } = before.score;
  if (
    !verifiedPage(page, session, revision) ||
    !checkProjection(page) ||
    page.tabbed !== before.tabbed ||
    (before.tabbed && !validDocumentPage(page)) ||
    page.project?.id !== before.project?.id ||
    page.voice !== request.voice ||
    page.staff !== (request.staff ?? page.score.parts[0]?.staves[0]?.staff) ||
    (page.score.revision === revision &&
      (page.staff !== before.staff || page.voice !== before.voice || !repeatWindowsAgree(before.score, page.score)))
  )
    return false;

  const stop = page.stops[page.caret];
  const active = activePart(page)?.staves.find(({ staff }) => staff === page.staff);
  const caret = request.caret;
  if (!stop || !active || !caret || !staffVoices(active).includes(page.voice)) return false;

  const head = "measure" in caret && page.score.measures.find(({ measure }) => measure === caret.measure);
  if (!head) {
    const number = "number" in caret ? caret.number : origin.number;
    return (
      ("number" in caret || page.score.revision !== revision) &&
      stop.number === Math.min(number, page.score.measureCount) &&
      navigationPlacement(page, page.score, active, stop, null, request.step, "number" in caret ? caret.onset : "first")
    );
  }
  if (
    !("measure" in caret) ||
    !sameBar(stop, head) ||
    !navigationStops(page, page.score, active, request.step, caret.onset)
  )
    return false;
  const wanted = fraction(caret.onset);
  const resolved = page.stops.findLastIndex(
    (stop) => sameBar(stop, head) && compare(fraction(stop.onset), wanted) <= 0n,
  );
  if (page.caret !== resolved) return false;
  if (stop.event !== null || stop.onset === caret.onset) return true;
  // Rust keeps an exact stop inside a gap. It can only clamp it at a shortened bar's end.
  const end = projectedBarEnd(page.score, page.score.measures.indexOf(head));
  return !!end && compare(wanted, end) >= 0n;
}

function verifiedPassageAnswer(submission: PassageSubmission, answer: Submitted): boolean {
  const { intent, request, target } = submission;
  const { reply, page, beatClipboard } = answer;
  const before = target.source.page;
  if (
    !reply ||
    !verifiedPage(page, intent.session, intent.expected) ||
    (before.tabbed && !validDocumentPage(page)) ||
    page.staff !== request.staff ||
    page.voice !== request.voice ||
    activePart(page)?.part !== target.landing.part ||
    page.project?.id !== before.project?.id ||
    page.tabbed !== before.tabbed ||
    (beatClipboard != null &&
      (!/^[^:]+:[0-9a-f]{32}$/.test(beatClipboard.token) ||
        !Number.isSafeInteger(beatClipboard.count) ||
        beatClipboard.count < 1 ||
        beatClipboard.count > MAX_CLIPBOARD_EVENTS))
  )
    return false;
  const { revision } = page.score;
  const sameGrid =
    page.score.measureCount === before.score.measureCount &&
    sameMeasureWindow(page.score.measures, before.score.measures);
  if (reply.result === "refused") {
    return (
      revision === intent.expected &&
      sameGrid &&
      page.lastOperation === before.lastOperation &&
      typeof reply.refusal?.reason === "string" &&
      typeof reply.refusal.message === "string" &&
      Array.isArray(reply.refusal.choices)
    );
  }
  if (reply.result === "stale") {
    return (
      reply.current === revision &&
      revision !== intent.expected &&
      page.lastOperation !== intent.operation &&
      beatClipboard?.token !== `${intent.session}:${intent.operation}`
    );
  }
  if (
    reply.result !== "done" ||
    reply.operation !== intent.operation ||
    !revisionAtLeast(reply.revision, intent.expected) ||
    !revisionAtLeast(revision, reply.revision)
  )
    return false;
  const { command } = intent.action.passage;
  if (command === "copy" || command === "cut") {
    if (
      !beatClipboard ||
      (beatClipboard.token === `${intent.session}:${intent.operation}` && beatClipboard.count !== target.count)
    )
      return false;
  }
  if (command === "copy") {
    return (
      reply.change?.kind === "unchanged" &&
      reply.revision === intent.expected &&
      (revision !== intent.expected ||
        (sameGrid &&
          page.lastOperation === before.lastOperation &&
          page.canUndo === before.canUndo &&
          page.canRedo === before.canRedo &&
          page.scratchDirty === before.scratchDirty &&
          page.project?.dirty === before.project?.dirty))
    );
  }
  const change = reply.change;
  if (
    change?.kind !== "edited" ||
    typeof change.transaction !== "string" ||
    !change.transaction ||
    !Array.isArray(change.notes) ||
    !change.notes.every((id) => typeof id === "string" && id) ||
    !Array.isArray(change.events) ||
    !change.events.every((id) => typeof id === "string" && id) ||
    reply.revision !== String(BigInt(intent.expected) + 1n)
  )
    return false;
  // Replayed receipts can accompany a newer projection. Never give that page an old selection.
  if (reply.revision !== revision) return true;
  if (!sameGrid) return false;
  const stop = page.stops[page.caret];
  const { bar, onset } = target.landing;
  const written = writtenBeat(page, page.caret);
  if (command === "technique") {
    const { range, selected } = target.source;
    if (range?.kind === "beats" && selectedBeats(page, { ...range, revision }).length !== target.count) return false;
    if (selected && (written?.cell.kind !== "notes" || !written.cell.notes.some(({ note }) => note === selected)))
      return false;
  }
  return (
    page.lastOperation === intent.operation &&
    page.canUndo &&
    !page.canRedo &&
    sameBar(stop, bar) &&
    stop?.onset === onset &&
    !!written &&
    ((command !== "clear" && command !== "cut") || written.cell.kind === "rest")
  );
}

function validSubmissionReply(answer: Submitted, intent: Intent): boolean {
  const { reply, page } = answer ?? {};
  if (!reply || !verifiedPage(page, intent.session, intent.expected)) return false;
  switch (reply.result) {
    case "done": {
      if (
        reply.operation !== intent.operation ||
        !reply.change ||
        !revisionAtLeast(page.score.revision, reply.revision)
      ) {
        return false;
      }
      const { change } = reply;
      if (change.kind === "unchanged") {
        return (
          reply.revision === intent.expected &&
          (page.score.revision !== intent.expected ||
            (intent.action.do === "undo" ? !page.canUndo : intent.action.do !== "redo" || !page.canRedo))
        );
      }
      const kind = intent.action.do === "undo" ? "undone" : intent.action.do === "redo" ? "redone" : "edited";
      return (
        change.kind === kind &&
        typeof change.transaction === "string" &&
        Array.isArray(change.notes) &&
        change.notes.every((note) => typeof note === "string") &&
        Array.isArray(change.events) &&
        change.events.every((event) => typeof event === "string") &&
        reply.revision === String(BigInt(intent.expected) + 1n) &&
        (page.score.revision !== reply.revision || page.lastOperation === intent.operation)
      );
    }
    case "refused":
      return typeof reply.refusal?.reason === "string" && typeof reply.refusal.message === "string";
    case "stale":
      return (
        reply.current === page.score.revision &&
        reply.current !== intent.expected &&
        page.lastOperation !== intent.operation
      );
    default:
      return false;
  }
}

/** Each attempt owns one transport handler, even if its deadline expires first. */
function attemptBar(port: SessionPort, submission: BarSubmission): Promise<BarAnswer> {
  const { intent, request } = submission;
  submission.pending += 1;
  return withinProjectWait(async () => {
    try {
      const answer = await port.submit(intent, request);
      if (!answer?.reply || !verifiedPage(answer.page, intent.session, intent.expected)) return "malformed";
      const { reply, page } = answer;
      if (
        reply.result === "refused" &&
        typeof reply.refusal?.reason === "string" &&
        typeof reply.refusal.message === "string" &&
        Array.isArray(reply.refusal.choices)
      )
        return answer;
      if (reply.result === "stale" && reply.current === page.score.revision) return answer;
      if (
        reply.result === "done" &&
        reply.operation === intent.operation &&
        revisionAtLeast(reply.revision, intent.expected) &&
        revisionAtLeast(page.score.revision, reply.revision) &&
        (reply.change?.kind === "unchanged"
          ? reply.revision === intent.expected
          : intent.action.command !== "copy" &&
            reply.change?.kind === "edited" &&
            reply.revision === String(BigInt(intent.expected) + 1n))
      ) {
        submission.acceptedRevision = reply.revision;
        return answer;
      }
      return "malformed";
    } catch (error) {
      if (error instanceof CallError && error.reason === "projectUncertain") submission.storageError = error;
      throw error;
    } finally {
      submission.pending -= 1;
    }
  }, "No bar action answer came.");
}

const messageOf = (error: unknown): string => (error instanceof Error ? error.message : String(error));

function lostSaveAuthority(reason: string): boolean {
  return (
    reason === "closedSession" ||
    reason === "sessionUnavailable" ||
    reason === "staleRevision" ||
    reason === "badRevision"
  );
}

function definiteCaretRefusal(error: unknown): boolean {
  if (
    !(error instanceof CallError) ||
    typeof error.reason !== "string" ||
    !error.reason.trim() ||
    !error.message.trim()
  )
    return false;
  const { reason } = error;
  return (
    !lostSaveAuthority(reason) &&
    reason !== "badAnswer" &&
    reason !== "projectUncertain" &&
    reason !== "projectUnavailable" &&
    reason !== "projectBusy" &&
    reason !== "projectStorageFailed"
  );
}

function unknownLifecycleReply(reason: string): boolean {
  return reason !== "staleRevision" && (lostSaveAuthority(reason) || reason === "badAnswer");
}

export async function withinProjectWait<T>(call: () => Promise<T>, timeout: string): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const deadline = new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error(timeout)), PROJECT_REPLY_MS);
    });
    return await Promise.race([call(), deadline]);
  } finally {
    clearTimeout(timer);
  }
}

/** A fresh number for each intent of the musician. */
function newOperation(): string {
  const bytes = new Uint8Array(16);
  do {
    crypto.getRandomValues(bytes);
  } while (bytes.every((byte) => byte === 0));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

// What the caret stands on.

export function currentStop(state: EditorState): CaretStop {
  const stop = state.page.stops[state.caret];
  if (!stop) throw new Error("the caret has no place");
  return stop;
}

export function currentBar(state: EditorState): BarView {
  const { measure } = currentStop(state);
  const { page } = state;
  const staff = activePart(page)?.staves.find(({ staff }) => staff === page.staff);
  const bar = staff?.bars.find((bar) => bar.measure === measure);
  if (bar) return bar;
  throw new Error("the caret has no bar");
}

export function currentCell(state: EditorState): Cell {
  const voice = currentBar(state).voices.find(({ voice }) => voice === state.page.voice);
  const cell = voice?.cells[currentStop(state).cell];
  if (!cell) throw new Error("the caret has no cell");
  return cell;
}

function hasTarget(cell: Cell, note: Name | null, event: Name | null): boolean {
  if (note !== null) return cell.kind === "notes" && cell.notes.some((own) => own.note === note);
  return cell.kind === "space" ? event === null : cell.event === event;
}

function lostNoteTarget(before: EditorState, page: Page, note: Name): boolean {
  const { session, revision } = before.page.score;
  if (
    page.score.session !== session ||
    page.score.revision === revision ||
    !revisionAtLeast(page.score.revision, revision)
  ) {
    return false;
  }
  const original = currentStop(before);
  const stop = page.stops[page.caret];
  if (
    !stop ||
    original.measure !== stop.measure ||
    original.onset !== stop.onset ||
    before.page.staff !== page.staff ||
    before.page.voice !== page.voice ||
    activePart(before.page)?.part !== activePart(page)?.part
  ) {
    return true;
  }
  const previous = currentCell(before);
  const current = cellIn(page.score, page.staff, page.voice, stop.measure, stop.cell);
  if (previous.kind !== "notes" || current?.kind !== "notes" || current.event !== previous.event) return true;
  const previousTone = previous.notes.find((tone) => tone.note === note);
  if (previousTone?.stop) return !sameFrettedTone(previous, current, note);
  const written = previousTone?.written;
  const target = current.notes.find((tone) => tone.note === note)?.written;
  return (
    !written ||
    written.step !== target?.step ||
    written.octave !== target.octave ||
    written.alteration !== target.alteration
  );
}

function sameFrettedTone(before: Cell | undefined, after: Cell | undefined, note: Name): boolean {
  if (before?.kind !== "notes" || after?.kind !== "notes" || before.event !== after.event) return false;
  const original = before.notes.find((tone) => tone.note === note)?.stop;
  const current = after.notes.find((tone) => tone.note === note)?.stop;
  return !!original && current?.string === original.string;
}

/** A queued click on retired ink needs the same locally listed target before it can anchor an edit. */
function retainsClickAnchor(click: Click, painted: Page | undefined, page: Page): boolean {
  const { staff, inside, view, note, string, place } = click;
  if (!painted || inside || staff !== painted.staff || staff !== page.staff || painted.voice !== page.voice) {
    return false;
  }
  const before = clickCell(painted, click);
  const after = clickCell(page, click);
  if (
    !before ||
    !after ||
    before.stop.number !== after.stop.number ||
    before.stop.event !== after.stop.event ||
    before.cell.kind !== after.cell.kind
  ) {
    return false;
  }
  if (note !== null) return sameFrettedTone(before.cell, after.cell, note);

  if (view === "tab") {
    if (string === null || !uniqueTabLane(painted, before.cell, string) || !uniqueTabLane(page, after.cell, string)) {
      return false;
    }
    const original = toneAtCaret(before.cell, before.ladder, view, string);
    const target = toneAtCaret(after.cell, after.ladder, view, string);
    return original?.note === target?.note;
  }

  if (place === null) return false;
  const oldPlace = nearestPlace(before.ladder, place);
  const newPlace = nearestPlace(after.ladder, place);
  if (oldPlace !== newPlace) return false;
  const original = toneAtCaret(before.cell, before.ladder, view, oldPlace, usesEnharmonicStaffPlaces(painted));
  const target = toneAtCaret(after.cell, after.ladder, view, newPlace, usesEnharmonicStaffPlaces(page));
  if (original?.note !== target?.note || (original && !sameFrettedTone(before.cell, after.cell, original.note))) {
    return false;
  }
  const oldPitch = original?.written ?? before.ladder.find(({ place }) => place === oldPlace)?.pitch;
  const newPitch = target?.written ?? after.ladder.find(({ place }) => place === newPlace)?.pitch;
  return (
    oldPitch !== undefined &&
    oldPitch.step === newPitch?.step &&
    oldPitch.octave === newPitch.octave &&
    oldPitch.alteration === newPitch.alteration
  );
}

function clickCell(page: Page, { measure, onset }: Click) {
  const stop = page.stops.find((stop) => stop.measure === measure && stop.onset === onset);
  const bar = barIn(page.score, page.staff, measure);
  const cell = stop && bar?.voices.find(({ voice }) => voice === page.voice)?.cells[stop.cell];
  if (!stop || !bar || !cell || (cell.kind === "space" ? null : cell.event) !== stop.event) return null;
  return { stop, cell, ladder: bar.ladder };
}

function uniqueTabLane(page: Page, cell: Cell, string: number): boolean {
  const instrument = activePart(page)?.instrument;
  return (
    instrument?.kind === "fretted" &&
    instrument.strings.some((open) => open.string === string) &&
    (cell.kind !== "notes" || cell.notes.filter((tone) => tone.stop?.string === string).length <= 1)
  );
}

/** Resolves the preferred tone, or the lane or nearest staff position in score order. */
function toneAtCaret(
  cell: Cell,
  ladder: BarView["ladder"],
  view: View,
  at: number,
  inferPlace = false,
  wanted?: Name | null,
): NoteView | undefined {
  if (cell.kind !== "notes") return undefined;
  const { notes } = cell;
  const named = notes.find((note) => note.note === wanted);
  if (named) return named;
  if (view === "tab") return notes.find((note) => note.stop?.string === at);
  const distance = (note: NoteView) => Math.abs((placeOf(ladder, note, inferPlace) ?? at) - at);
  return [...notes].sort((a, b) => distance(a) - distance(b))[0];
}

function caretNotePlacement(state: EditorState, wanted?: Name | null) {
  const cell = currentCell(state);
  const ladder = state.view === "staff" ? currentBar(state).ladder : [];
  const at = state.view === "tab" ? state.string : state.place;
  const inferPlace = state.view === "staff" && usesEnharmonicStaffPlaces(state.page);
  const note = toneAtCaret(cell, ladder, state.view, at, inferPlace, wanted);
  const selection = { selected: note?.note ?? null, string: note?.stop?.string ?? state.string };
  if (state.view === "tab") return selection;
  return {
    ...selection,
    place: note
      ? (placeOf(ladder, note, inferPlace) ?? state.place)
      : usesFrettedStaffBounds(state.page)
        ? nearestPlace(ladder, state.place)
        : state.place,
  };
}

function cellIn(score: ScoreWindow, staff: Name, voice: number, measure: Name, index: number): Cell | undefined {
  return barIn(score, staff, measure)?.voices.find((own) => own.voice === voice)?.cells[index];
}

function barIn(score: ScoreWindow, staff: Name, measure: Name): BarView | undefined {
  const own = partForStaff(score, staff)?.staves.find((own) => own.staff === staff);
  return own?.bars.find((bar) => bar.measure === measure);
}

export function selectedNote(state: EditorState): NoteView | null {
  const cell = currentCell(state);
  if (cell.kind !== "notes") return null;
  return cell.notes.find((note) => note.note === state.selected) ?? null;
}

function anchoredEditBlocked(state: EditorState) {
  return state.typed || state.range || state.barDecision || (state.problem && state.problem.kind !== "refused");
}

/** The host supplies the exact outgoing edge or the sole eligible destination. */
export function tieGesture(state: EditorState): TieGesture | null {
  if (state.page.score.nonlinearForm || state.page.score.tieEditingUnavailable || anchoredEditBlocked(state))
    return null;
  const note = selectedNote(state);
  const to = note?.tieTo ?? note?.tieCandidate;
  if (!note || !to || isSingleNoteArticulation(note.articulation)) return null;
  return {
    do: "tie",
    endpoint: "from",
    basis: state,
    edit: { do: "setTie", from: note.note, to, enabled: note.tieTo === undefined },
  };
}

/** A selected destination may remove the exact incoming edge issued by the host. */
export function incomingTieGesture(state: EditorState): TieGesture | null {
  if (state.page.score.nonlinearForm || state.page.score.tieEditingUnavailable || anchoredEditBlocked(state))
    return null;
  const note = selectedNote(state);
  if (!note?.tieFrom) return null;
  return {
    do: "tie",
    endpoint: "to",
    basis: state,
    edit: { do: "setTie", from: note.tieFrom, to: note.note, enabled: false },
  };
}

function matchesTie(state: EditorState, { endpoint, edit }: TieGesture): boolean {
  const available = (endpoint === "to" ? incomingTieGesture(state) : tieGesture(state))?.edit;
  return available?.from === edit.from && available.to === edit.to && available.enabled === edit.enabled;
}

/** No target is inferred from pitch, vocabulary, or position. The host supplies the exact pair. */
export function transitionSelection(state: EditorState) {
  if (anchoredEditBlocked(state)) return null;
  const { page } = state;
  const origin = currentStop(state);
  const attack = currentCell(state);
  const note = selectedNote(state);
  const target = note?.transitionCandidate;
  if (
    !note ||
    !target ||
    origin.within !== 0 ||
    attack.kind !== "notes" ||
    attack.event !== origin.event ||
    attack.onset !== origin.onset ||
    !validTransitionProjection(page)
  )
    return null;
  const anchor = transitionTarget(page, origin, target);
  return anchor === undefined
    ? null
    : {
        from: note.note,
        to: target.note,
        ascending: target.ascending,
        current: note.transitionTo?.kind,
        target: anchor,
      };
}

/** A checked candidate either has a visible position or explicitly names the off-page destination. */
function transitionTarget(page: Page, origin: CaretStop, target: TransitionCandidate) {
  if (target.clipped === true) return null;
  const find = (measure: Name, cell: number) => {
    const attack = cellIn(page.score, page.staff, page.voice, measure, cell);
    return attack?.kind === "notes" && attack.notes.some(({ note }) => note === target.note)
      ? { measure, cell, event: attack.event, onset: attack.onset }
      : undefined;
  };
  const index = page.score.measures.findIndex(({ measure }) => measure === origin.measure);
  const next = page.score.measures[index + 1];
  return find(origin.measure, origin.cell + 1) ?? (next && find(next.measure, 0));
}

export function transitionGesture(state: EditorState, kind: TransitionKind): TransitionGesture | null {
  const match = transitionSelection(state);
  if (
    !match ||
    !isTransitionKind(kind) ||
    (kind === "hammerOn" && !match.ascending) ||
    (kind === "pullOff" && match.ascending)
  )
    return null;
  return {
    do: "transition",
    basis: state,
    kind,
    edit: { do: "setTransition", from: match.from, to: match.to, kind: match.current === kind ? "off" : kind },
  };
}

function matchesTransition(state: EditorState, { kind, edit }: TransitionGesture): boolean {
  const available = transitionGesture(state, kind)?.edit;
  return (
    edit.do === "setTransition" &&
    available?.from === edit.from &&
    available.to === edit.to &&
    available.kind === edit.kind
  );
}

/** Bind even a historical receipt, stale result or refusal to the requested document and placement. */
function verifiedTransitionReply(
  intent: Intent,
  { page, reply }: Submitted,
  edit: TransitionGesture["edit"],
  before: EditorState,
  request: PageRequest,
): boolean {
  const origin = currentStop(before);
  const sourcePage = before.page;
  if (
    !verifiedRecoveryPage(page, sourcePage, request, origin) ||
    activePart(page)?.part !== activePart(sourcePage)?.part ||
    !validTransitionProjection(page)
  )
    return false;
  const { score } = page;
  const caret = page.stops[page.caret];
  if (!caret || !verifiedRequestedWindow(page, request)) return false;
  const current = score.revision;
  const initial = intent.expected;
  const sameWindow = () =>
    sourcePage.score.measureCount === score.measureCount &&
    sameMeasureWindow(sourcePage.score.measures, score.measures);
  if (current === initial && (!sameWindow() || sourcePage.lastOperation !== page.lastOperation)) return false;
  if (reply.result === "refused") {
    return (
      typeof reply.refusal?.reason === "string" &&
      typeof reply.refusal.message === "string" &&
      Array.isArray(reply.refusal.choices) &&
      page.lastOperation !== intent.operation
    );
  }
  if (reply.result === "stale") {
    return reply.current === current && current !== initial && page.lastOperation !== intent.operation;
  }
  if (!verifiedTransitionReceipt(intent, reply)) return false;
  const { change, revision } = reply;
  if (!revisionAtLeast(page.score.revision, revision)) return false;
  if (page.score.revision !== revision) return true;
  if (change.kind === "edited" && page.lastOperation !== intent.operation) return false;
  if (!sameWindow()) return false;
  const source = cellIn(page.score, page.staff, page.voice, caret.measure, caret.cell);
  const tone = source?.kind === "notes" ? source.notes.find((note) => note.note === edit.from) : undefined;
  const candidate = tone?.transitionCandidate;
  const issued = selectedNote(before)?.transitionCandidate;
  if (
    !tone ||
    !candidate ||
    !issued ||
    candidate.note !== issued.note ||
    candidate.ascending !== issued.ascending ||
    candidate.clipped !== issued.clipped ||
    origin.event !== caret.event ||
    origin.onset !== caret.onset
  )
    return false;
  const originalTarget = transitionTarget(sourcePage, origin, issued);
  const acknowledgedTarget = transitionTarget(page, caret, candidate);
  if (
    originalTarget === undefined ||
    acknowledgedTarget === undefined ||
    originalTarget?.measure !== acknowledgedTarget?.measure ||
    originalTarget?.cell !== acknowledgedTarget?.cell ||
    originalTarget?.event !== acknowledgedTarget?.event ||
    originalTarget?.onset !== acknowledgedTarget?.onset
  )
    return false;
  // An unrelated cross-bar candidate can appear or disappear at quota on the same-bar source measure.
  if (
    originalTarget?.measure !== origin.measure &&
    sourcePage.score.measures.find(({ measure }) => measure === origin.measure)?.actualLength !==
      score.measures.find(({ measure }) => measure === caret.measure)?.actualLength
  )
    return false;
  const link = tone.transitionTo;
  return edit.kind === "off" ? link === undefined : link?.note === edit.to && link.kind === edit.kind;
}

function verifiedTransitionReceipt(intent: Intent, reply: Reply): reply is Extract<Reply, { result: "done" }> {
  if (reply.result !== "done" || reply.operation !== intent.operation) return false;
  const { change, revision } = reply;
  if (change?.kind === "unchanged") return revision === intent.expected;
  return (
    change?.kind === "edited" &&
    typeof change.transaction === "string" &&
    !!change.transaction &&
    Array.isArray(change.notes) &&
    change.notes.length === 0 &&
    Array.isArray(change.events) &&
    change.events.length === 0 &&
    revision === String(BigInt(intent.expected) + 1n)
  );
}

function verifiedRequestedWindow(page: Page, request: PageRequest): boolean {
  const { score } = page;
  const caret = page.stops[page.caret];
  if (!caret || !Number.isSafeInteger(score.measureCount) || score.measureCount < 1) return false;
  const count = Math.min(request.count, score.measureCount);
  // Match the host's clamped window, which moves only far enough to include the resolved caret.
  const first = Math.max(
    Math.min(request.first, score.measureCount - count + 1, caret.number),
    caret.number - count + 1,
  );
  return score.measures.length === count && score.measures.every((bar, index) => bar.number === first + index);
}

function hasWrittenLane(page: Page, original: Page): boolean {
  const staff = partForStaff(page.score, original.staff)?.staves.find(({ staff }) => staff === original.staff);
  return staff?.bars.some(({ voices }) => voices.some(({ voice }) => voice === original.voice)) ?? false;
}

function hasTransitionLane(page: Page, original: Page): boolean {
  const staff = partForStaff(page.score, original.staff)?.staves.find(({ staff }) => staff === original.staff);
  return staffVoices(staff).includes(original.voice);
}

/** Only an authentic historical receipt can lead to checking a reported missing lane. */
function recoverableTransitionReply(
  intent: Intent,
  { page, reply }: Submitted,
  before: EditorState,
  request: PageRequest,
): boolean {
  return (
    verifiedTransitionReceipt(intent, reply) &&
    verifiedRecoveryPage(
      page,
      before.page,
      { ...request, staff: page.staff, voice: page.voice },
      currentStop(before),
    ) &&
    revisionAtLeast(page.score.revision, reply.revision) &&
    page.score.revision !== reply.revision &&
    page.lastOperation !== intent.operation &&
    !hasTransitionLane(page, before.page) &&
    verifiedRequestedWindow(page, request) &&
    validTransitionProjection(page)
  );
}

export function dynamicAttack(state: EditorState) {
  const { staff } = state.page;
  const { measure, onset, event } = currentStop(state);
  const cell = currentCell(state);
  if (cell.kind !== "notes" || cell.onset !== onset || cell.event !== event) return null;
  const note = cell.notes.find((tone) => tone.note === state.selected);
  if (!note || (!note.stop && !note.written)) return null;
  const bar = currentBar(state);
  const { staffMarks, voiceOverrides } = dynamicsInBar(bar);
  return {
    note: note.note,
    position: { staff, measure, onset },
    level: staffMarks.get(onset)?.level,
    editable: bar.voices.length === 1 && !voiceOverrides.has(onset),
  };
}

export function dynamicGesture(state: EditorState, level: DynamicLevel): DynamicGesture | null {
  const attack = dynamicAttack(state);
  if (!attack?.editable || anchoredEditBlocked(state)) return null;
  const { note, position } = attack;
  return {
    do: "dynamic",
    note,
    edit: attack.level === level ? { do: "removeDynamic", ...position } : { do: "setDynamic", ...position, level },
  };
}

export function hasRemovableBarDynamic(state: EditorState): boolean {
  return !anchoredEditBlocked(state) && dynamicsInBar(currentBar(state)).removable.size > 0;
}

export function removeBarDynamic(state: EditorState, mark: DynamicMark): DynamicGesture | null {
  if (mark.voice !== null || anchoredEditBlocked(state)) return null;
  const bar = currentBar(state);
  const { staffMarks, removable } = dynamicsInBar(bar);
  const { onset } = mark;
  if (staffMarks.get(onset) !== mark || !removable.has(onset)) return null;
  return {
    do: "dynamic",
    note: null,
    edit: { do: "removeDynamic", staff: state.page.staff, measure: bar.measure, onset },
  };
}

function matchesDynamic(state: EditorState, gesture: DynamicGesture): boolean {
  const { edit, note } = gesture;
  if (anchoredEditBlocked(state) || state.page.staff !== edit.staff) return false;
  const bar = currentBar(state);
  if (bar.measure !== edit.measure || bar.voices.length !== 1) return false;
  if (note === null) {
    return edit.do === "removeDynamic" && dynamicsInBar(bar).removable.has(edit.onset);
  }
  const attack = dynamicAttack(state);
  return (
    !!attack?.editable &&
    attack.note === note &&
    attack.position.onset === edit.onset &&
    (edit.do === "setDynamic" ? attack.level !== edit.level : attack.level !== undefined)
  );
}
/** Finds the selected fretted tone when the editor can accept a technique gesture. */
export function techniqueTarget(state: EditorState): NoteView | null {
  if (
    state.typed ||
    state.range ||
    state.barDecision ||
    (state.problem && state.problem.kind !== "refused") ||
    !isFretted(state)
  ) {
    return null;
  }
  const note = selectedNote(state);
  return note?.stop && !note.transitionFrom && !note.transitionTo ? note : null;
}

/** Once linked ink is ready, only an ordinary, playable stopped tone can be edited. */
export function bendTarget(state: EditorState) {
  const note = techniqueTarget(state);
  const cell = currentCell(state);
  const position = currentStop(state);
  const instrument = activePart(state.page)?.instrument;
  if (
    !note?.stop ||
    !note.written ||
    !note.sounding ||
    !validPitch(note.sounding, "sounding") ||
    note.midi === null ||
    note.midi >= 127 ||
    pitchMidi(note.sounding) !== note.midi ||
    note.percussion !== null ||
    note.letRing ||
    note.palmMute ||
    note.articulation ||
    note.vibrato ||
    note.tieFrom ||
    note.tieTo ||
    note.tieEndpoint ||
    cell.kind !== "notes" ||
    cell.event !== position.event ||
    cell.onset !== position.onset ||
    position.within !== 0 ||
    cell.tremoloBarVibrato ||
    instrument?.kind !== "fretted"
  )
    return null;
  const { string, fret } = note.stop;
  const open = instrument.strings.find((entry) => entry.string === string);
  if (
    !open ||
    !Number.isInteger(fret) ||
    fret < 1 ||
    fret + instrument.capo > instrument.highestFret ||
    open.midi + fret + instrument.capo !== note.midi
  )
    return null;
  return { note: note.note, stop: note.stop, written: note.written, midi: note.midi, bend: note.bend };
}

function matchesBendDraft(state: EditorState, basis: BendDraft): boolean {
  const target = bendTarget(state);
  return (
    target?.note === basis.note &&
    target.midi === basis.midi &&
    target.stop.string === basis.stop.string &&
    target.stop.fret === basis.stop.fret &&
    sameBend(target.bend, basis.bend) &&
    activePart(state.page)?.part === basis.part
  );
}

export function markedTechnique(note: NoteView | null): TechniqueKind | null {
  if (!note?.stop) return null;
  if (note.letRing) return "setLetRing";
  if (note.palmMute) return "setPalmMute";
  return note.articulation ?? null;
}

/** A tone with an active mark must clear it explicitly before applying another. */
export function techniqueEdit(state: EditorState, kind: TechniqueKind): TechniqueEdit | null {
  const note = techniqueTarget(state);
  if (!note || note.vibrato || note.bend || !Object.hasOwn(TECHNIQUES, kind)) return null;
  const mark = markedTechnique(note);
  if (mark !== null && mark !== kind) return null;
  if (isLocalFrettedTechnique(kind) && !eligibleLocalTechnique(state, note, kind)) return null;

  const target = { note: note.note, enabled: mark === null };
  return kind === "setLetRing" || kind === "setPalmMute"
    ? { do: kind, ...target }
    : { do: "setArticulation", articulation: kind, ...target };
}

function eligibleLocalTechnique(state: EditorState, note: NoteView, kind: SingleNoteArticulation): boolean {
  const cell = currentCell(state);
  const position = currentStop(state);
  const instrument = activePart(state.page)?.instrument;
  if (
    !note.stop ||
    !note.written ||
    !note.sounding ||
    !validPitch(note.sounding, "sounding") ||
    note.midi !== pitchMidi(note.sounding) ||
    note.percussion !== null ||
    note.tieFrom ||
    note.tieTo ||
    note.tieEndpoint ||
    cell.kind !== "notes" ||
    cell.event !== position.event ||
    cell.onset !== position.onset ||
    position.within !== 0 ||
    cell.tremoloBarVibrato ||
    instrument?.kind !== "fretted" ||
    !validPickingDuration(kind, cell.value)
  )
    return false;
  const { string, fret } = note.stop;
  const open = instrument.strings.find((entry) => entry.string === string);
  const highest = instrument.highestFret - instrument.capo;
  if (
    !open ||
    !Number.isInteger(fret) ||
    fret < 0 ||
    fret > highest ||
    note.midi !== open.midi + instrument.capo + fret
  )
    return false;
  return kind === "naturalHarmonic" || kind === "artificialHarmonic"
    ? harmonicTarget(kind, note.midi, fret, highest) !== null
    : true;
}

export function vibratoGesture(state: EditorState, strength: FrettedVibrato): VibratoGesture | null {
  const note = techniqueTarget(state);
  if (
    !note ||
    note.bend ||
    note.tieFrom ||
    note.tieTo ||
    note.tieEndpoint ||
    markedTechnique(note) ||
    !Object.hasOwn(VIBRATO, strength)
  )
    return null;
  return { do: "vibrato", note: note.note, strength, vibrato: note.vibrato === strength ? "off" : strength };
}

export function tremoloBarVibratoGesture(
  state: EditorState,
  strength: FrettedVibrato,
): TremoloBarVibratoGesture | null {
  const note = techniqueTarget(state);
  if (!note || !Object.hasOwn(TREMOLO_BAR_VIBRATO, strength)) return null;
  const cell = currentCell(state);
  if (
    cell.kind !== "notes" ||
    cell.event !== currentStop(state).event ||
    !eligibleTremoloBarAttack(cell.notes, activePart(state.page)?.instrument)
  ) {
    return null;
  }
  return {
    do: "tremoloBarVibrato",
    event: cell.event,
    note: note.note,
    strength,
    vibrato: cell.tremoloBarVibrato === strength ? "off" : strength,
  };
}

function matchesTechnique(state: EditorState, edit: TechniqueEdit | VibratoChoice): boolean {
  if (edit.do === "vibrato") {
    const selected = vibratoGesture(state, edit.strength);
    return selected !== null && selected.note === edit.note && selected.vibrato === edit.vibrato;
  }
  if (edit.do === "tremoloBarVibrato") {
    const selected = tremoloBarVibratoGesture(state, edit.strength);
    return selected?.event === edit.event && selected.note === edit.note && selected.vibrato === edit.vibrato;
  }
  const selected = techniqueEdit(state, techniqueKind(edit));
  return selected?.do === edit.do && selected.note === edit.note && selected.enabled === edit.enabled;
}

/** The staff position uses a note's written spelling when the cursor is on that selected note. */
export function pitchAtCaret(state: EditorState, note = selectedNote(state)): Pitch | undefined {
  const { ladder } = currentBar(state);
  if (note?.written && placeOf(ladder, note, usesEnharmonicStaffPlaces(state.page)) === state.place)
    return note.written;
  return ladder.find(({ place }) => place === state.place)?.pitch;
}

/** The length of the note or rest at the caret, or what a new one would get. */
export function currentValue(state: EditorState): WrittenValue {
  const cell = currentCell(state);
  return cell.kind === "space" ? state.step : cell.value;
}

/** Where a note stands on the staff. An accidental does not move it. */
function placeOf(ladder: BarView["ladder"], { written }: NoteView, inferPlace = false): number | undefined {
  if (!written) return;
  const listed = ladder.find(({ pitch }) => pitch.step === written.step && pitch.octave === written.octave)?.place;
  if (listed !== undefined || !inferPlace) return listed;

  // An existing note can use an enharmonic position outside the empty ladder.
  const anchor = ladder[0];
  if (!anchor) return;
  const height = ({ step, octave }: Pitch) => octave * 7 + "CDEFGAB".indexOf(step);
  return anchor.place + height(written) - height(anchor.pitch);
}

/** The place itself, or the last one with a pitch on that side. Drums have no pitches. */
function nearestPlace(ladder: BarView["ladder"], place: number): number {
  const [low = place, high = place] = [ladder[0]?.place, ladder.at(-1)?.place];
  return Math.min(high, Math.max(low, place));
}

function currentPlace(state: EditorState): Place {
  const { measure, onset } = currentStop(state);
  return { staff: state.page.staff, voice: state.page.voice, measure, onset };
}

export function isFretted(state: EditorState): boolean {
  return activePart(state.page)?.instrument.kind === "fretted";
}
