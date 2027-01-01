/**
 * The calls between the desktop and the Rust session. The Rust side of each
 * record is in apps/desktop/session/src/protocol.rs.
 *
 * Tests and the browser preview send the same calls as one line of JSON:
 *
 *   {"call":"open","score":"guitar","page":{...}}
 *   {"call":"read","session":"s1","page":{...}}
 *   {"call":"overview","session":"s1","revision":"1","first":1,"count":256}
 *   {"call":"submit","intent":{...},"page":{...}}
 *
 * The answer is {"ok":...} with the value that the port below returns, or
 * {"error":{"reason":"...","message":"..."}} when the call itself is wrong, for
 * example because its session is closed.
 */
import type {
  Bend,
  Clef,
  DynamicLevel,
  Exact,
  FrettedArticulation,
  FrettedVibrato,
  HarmonicView,
  Name,
  PickStroke,
  Pitch,
  RepeatSection,
  ScoreWindow,
  SingleNoteArticulation,
  Stop,
  TransitionKind,
  WrittenValue,
} from "@too-loud/notation-adapter";
import type { Preview, PreviewCall } from "../playback/player.ts";
import type { Overview, OverviewCall } from "./overview.ts";
import type { ScoreExportCall, ScoreExportFolder, ScoreExportResult } from "./score-export.ts";

/** The scores that the session can open. All of them are original examples. */
export type ScoreChoice =
  | "guitar"
  | "bass4"
  | "electricGuitar6"
  | "electricGuitar7"
  | "electricGuitar8"
  | "electricGuitar9"
  | "guitarDuo"
  | "longGuitar"
  | "piano"
  | "percussion"
  | "clarinet";

export interface Place {
  readonly staff: Name;
  readonly voice: number;
  readonly measure: Name;
  readonly onset: Exact;
}

export interface SongMetadata {
  readonly title: string;
  readonly artist: string;
  readonly author: string;
}

export const EMPTY_SONG_METADATA: SongMetadata = { title: "", artist: "", author: "" };

export type RetunePolicy = "frets" | "pitches";

export interface RetuneChoice {
  readonly note: Name;
  readonly string: number;
}

export interface RetuneDecision extends RetuneChoice {
  readonly bar: number;
  readonly onset: Exact;
  readonly pitch: Pitch;
  readonly stops: readonly Stop[];
}

export type BarContextEdit = { readonly staff: Name; readonly at: BarPoint } & (
  | { readonly do: "setMeter"; readonly meter: BarInsertion["meter"] }
  | { readonly do: "setWrittenKey"; readonly fifths: number }
  | { readonly do: "setClef"; readonly clef: Clef }
  | { readonly do: "removeWrittenKey" }
  | { readonly do: "removeClef" }
);

export interface RepeatSectionEdit {
  readonly do: "setRepeatSection";
  readonly staff: Name;
  readonly at: BarPoint;
  readonly replace?: number;
  readonly section: RepeatSection | "off";
}

/** One project edit. Edits from inspector and section dialogs are submitted on their own. */
export type Edit =
  | BarContextEdit
  | RepeatSectionEdit
  | ({ readonly do: "setSongMetadata" } & SongMetadata)
  /** An empty label explicitly removes the mark from this written bar. */
  | { readonly do: "setSection"; readonly at: BarPoint; readonly label: string }
  | {
      readonly do: "retuneElectric";
      readonly part: Name;
      readonly tuning: readonly Pitch[];
      readonly preserve: RetunePolicy;
      readonly choices: readonly RetuneChoice[];
    }
  | {
      readonly do: "setCapo";
      readonly part: Name;
      readonly capo: number;
      readonly preserve: RetunePolicy;
      readonly choices: readonly RetuneChoice[];
    }
  | { readonly do: "insertFret"; readonly at: Place; readonly value: WrittenValue; readonly stop: Stop }
  | {
      readonly do: "insertWritten";
      readonly at: Place;
      readonly value: WrittenValue;
      readonly pitch: Pitch;
      /** Null for an instrument without frets, or to ask which free strings can play it. */
      readonly string: number | null;
    }
  | { readonly do: "insertRest"; readonly at: Place; readonly value: WrittenValue }
  | { readonly do: "addFret"; readonly event: Name; readonly stop: Stop }
  | { readonly do: "addWritten"; readonly event: Name; readonly pitch: Pitch; readonly string: number | null }
  | { readonly do: "changeFret"; readonly note: Name; readonly stop: Stop }
  | { readonly do: "setTie"; readonly from: Name; readonly to: Name; readonly enabled: boolean }
  | { readonly do: "setTransition"; readonly from: Name; readonly to: Name; readonly kind: TransitionKind | "off" }
  | { readonly do: "setLetRing"; readonly note: Name; readonly enabled: boolean }
  | { readonly do: "setPalmMute"; readonly note: Name; readonly enabled: boolean }
  | { readonly do: "setVibrato"; readonly note: Name; readonly vibrato: FrettedVibrato | "off" }
  | { readonly do: "setBend"; readonly note: Name; readonly bend: Bend | "off" }
  | { readonly do: "setTremoloBarVibrato"; readonly event: Name; readonly vibrato: FrettedVibrato | "off" }
  | {
      readonly do: "setArticulation";
      readonly note: Name;
      readonly articulation: FrettedArticulation;
      readonly enabled: boolean;
    }
  | ({ readonly do: "setDynamic"; readonly level: DynamicLevel } & Pick<Place, "staff" | "measure" | "onset">)
  | ({ readonly do: "removeDynamic" } & Pick<Place, "staff" | "measure" | "onset">)
  /** Without a string the note keeps the one it has. */
  | { readonly do: "changePitch"; readonly note: Name; readonly pitch: Pitch; readonly string: number | null }
  | { readonly do: "changeDuration"; readonly event: Name; readonly value: WrittenValue }
  | { readonly do: "deleteNote"; readonly note: Name }
  | { readonly do: "deleteEvent"; readonly event: Name };

export type BarCommand =
  "copy" | "cut" | "clear" | "paste" | "pasteInsert" | "duplicate" | "insertBefore" | "insertAfter" | "delete";

export interface BarInsertion {
  readonly count: number;
  readonly meter: { readonly beats: number; readonly unit: number };
}

export interface BarPoint {
  readonly measure: Name;
  readonly number: number;
}

export interface BeatEndpoint {
  readonly bar: BarPoint;
  readonly onset: Exact;
  readonly event: Name;
}

interface BeatScope {
  readonly part: Name;
  readonly staff: Name;
  readonly voice: number;
}

export interface PassageRange extends BeatScope {
  readonly from: BeatEndpoint;
  readonly to: BeatEndpoint;
}

export interface PassageCaret extends BeatScope {
  readonly bar: BarPoint;
  readonly onset: Exact;
}

const PASSAGE_TECHNIQUES = [
  "setLetRing",
  "setPalmMute",
  "dead",
  "staccato",
  "accent",
  "heavyAccent",
  "tenuto",
] as const;
export type PassageTechnique = (typeof PASSAGE_TECHNIQUES)[number];

export function isPassageTechnique(value: unknown): value is PassageTechnique {
  return PASSAGE_TECHNIQUES.some((kind) => kind === value);
}

export type Passage =
  | { readonly command: "copy" | "cut"; readonly range: PassageRange; readonly previous: string | null }
  | { readonly command: "clear"; readonly range: PassageRange }
  | {
      readonly command: "paste";
      readonly at: PassageCaret;
      readonly range?: PassageRange;
      readonly clipboard: string;
      readonly replace: boolean;
    }
  | {
      readonly command: "technique";
      readonly range: PassageRange;
      readonly technique: PassageTechnique;
      readonly enabled: boolean;
    };

export interface BeatClipboard {
  readonly token: string;
  readonly count: number;
}

export type GuitarPreset =
  "guitar" | "bass4" | "electricGuitar6" | "electricGuitar7" | "electricGuitar8" | "electricGuitar9";

export type StructureAction =
  | { readonly do: "addGuitar"; readonly part: Name; readonly preset: GuitarPreset }
  | { readonly do: "movePart"; readonly part: Name; readonly direction: "up" | "down" }
  | { readonly do: "deletePart"; readonly part: Name; readonly confirmed: boolean }
  | { readonly do: "addVoice"; readonly staff: Name; readonly voice: number };

export type Action =
  | StructureAction
  | { readonly do: "edit"; readonly edits: readonly Edit[] }
  | { readonly do: "undo" }
  | { readonly do: "redo" }
  | { readonly do: "beats"; readonly passage: Passage }
  | {
      readonly do: "bars";
      readonly command: BarCommand;
      readonly from: BarPoint;
      readonly to: BarPoint;
      readonly clipboard?: string | null;
      readonly replace?: boolean;
      readonly insert?: BarInsertion;
    };

export interface Intent {
  readonly session: Name;
  /** The revision on which the musician acted. */
  readonly expected: string;
  /** 32 hexadecimal digits. A retry after a lost reply sends the same ones. */
  readonly operation: string;
  readonly action: Action;
}

/** Where the caret should be. Rust answers with the nearest place that exists. */
export type CaretRequest =
  { readonly measure: Name; readonly onset: Exact } | { readonly number: number; readonly onset: "first" | "last" };

/** What the desktop wants to see. */
export interface PageRequest {
  /** The number of the first bar, counted from 1. */
  readonly first: number;
  readonly count: number;
  /** The input duration, which sets the caret stops in empty time. */
  readonly step: WrittenValue;
  readonly staff: Name | null;
  readonly voice: number;
  readonly caret: CaretRequest | null;
}

/** One place where the caret can stand, in the order of time. */
export interface CaretStop {
  readonly measure: Name;
  readonly number: number;
  readonly onset: Exact;
  /** For the reader: "1" is the first beat, "4 1/2" the second half of the fourth. */
  readonly beat: string;
  /** The cell that holds this place, and how far into it: 0 at its onset, below 1. */
  readonly cell: number;
  readonly within: number;
  readonly event: Name | null;
}

export interface Page {
  readonly score: ScoreWindow;
  readonly songMetadata?: SongMetadata;
  /** Exact quarter notes per minute throughout the performance, or null if the rate varies. */
  readonly constantQuarterTempo?: string | null;
  /** The operation that advanced the revision, or null in a newly opened session. */
  readonly lastOperation: string | null;
  readonly staff: Name;
  readonly voice: number;
  readonly stops: readonly CaretStop[];
  /** The index in `stops`. */
  readonly caret: number;
  readonly canUndo: boolean;
  readonly canRedo: boolean;
  readonly undoHistoryTruncated?: true;
  readonly project?: ProjectStatus | null;
  readonly tabbed?: true;
  /** Whether the scratch content differs from the original score. */
  readonly scratchDirty?: boolean;
  /** Media stays with the score authority. The window receives only its current token and size. */
  readonly clipboard?: { readonly token: string; readonly count: number } | null;
}

export interface ProjectStatus {
  readonly id: string;
  readonly dirty: boolean;
}

/** Local deadline for a desktop project intent. */
export const PROJECT_REPLY_MS = 5000;

interface ProjectTarget {
  readonly session: Name;
  readonly revision: string;
}

/** An opaque, lineage-scoped identifier of one explicit Save. */
type SavedVersionId = string;

type SavedVersionAction =
  | { readonly action: "listVersions"; readonly cursor?: never; readonly head?: never }
  | { readonly action: "listVersions"; readonly cursor: SavedVersionId; readonly head: SavedVersionId }
  | {
      readonly action: "compareVersions";
      readonly head: SavedVersionId;
      readonly before: SavedVersionId;
      readonly after: SavedVersionId;
    };

export type SavedVersionCall = ProjectTarget & SavedVersionAction;

interface RestoreVersionAction {
  readonly action: "restoreVersion";
  readonly id: string;
  readonly operation: string;
  readonly source: SavedVersionId;
  readonly head: SavedVersionId;
  readonly page: PageRequest;
}

/** A confirmed write to one live managed project. Every retry sends the same call. */
export type RestoreVersionCall = ProjectTarget & RestoreVersionAction;

type RestoreChange =
  | { readonly kind: "unchanged" }
  | {
      readonly kind: "edited";
      readonly transaction: Name;
      readonly notes: readonly [];
      readonly events: readonly [];
    };

export interface RestoreVersionResult extends Pick<RestoreVersionCall, "session" | "id" | "source" | "head"> {
  readonly kind: "restored";
  readonly reply: Omit<Extract<Reply, { result: "done" }>, "change"> & { readonly change: RestoreChange };
  /** Current page, which may be newer than the receipt on a retry. */
  readonly page: Page;
}

export interface SavedVersionList extends ProjectTarget {
  readonly kind: "versions";
  readonly head: SavedVersionId | null;
  readonly cursor: SavedVersionId | null;
  readonly versions: readonly SavedVersionId[];
  readonly nextCursor: SavedVersionId | null;
}

interface SavedLocation extends Place {
  readonly bar: number;
  readonly value: WrittenValue;
}

export interface SavedNoteFacts extends SavedLocation {
  readonly part: Name;
  readonly event: Name;
  readonly written: Pitch | null;
  readonly writtenOverride: Pitch | null;
  readonly stop: Stop | null;
  readonly midi: number | null;
  readonly bend?: Bend;
  readonly articulation?: SingleNoteArticulation;
  readonly harmonic?: HarmonicView;
}

export interface SavedEventFacts extends SavedLocation {
  readonly noteCount: number;
  readonly tremoloBarVibrato?: FrettedVibrato;
  readonly pickStroke?: PickStroke;
  readonly beatText?: string;
}

export interface SavedChange<T> {
  readonly id: Name;
  readonly before: T | null;
  readonly after: T | null;
}

export interface SavedChanges<T, Row = SavedChange<T>> {
  readonly added: number;
  readonly removed: number;
  readonly changed: number;
  readonly omitted: number;
  readonly sample: readonly Row[];
}

export interface SavedTransitionChange {
  readonly from: Name;
  readonly to: Name;
  readonly before: TransitionKind | null;
  readonly after: TransitionKind | null;
}

export type SavedTransitionChanges = SavedChanges<TransitionKind, SavedTransitionChange>;

export interface SavedVersionComparison extends ProjectTarget {
  readonly kind: "versionComparison";
  readonly head: SavedVersionId;
  readonly before: SavedVersionId;
  readonly after: SavedVersionId;
  readonly unchanged: boolean;
  readonly notes: SavedChanges<SavedNoteFacts>;
  readonly events: SavedChanges<SavedEventFacts>;
  readonly transitions?: SavedTransitionChanges;
  readonly scoreChanged: boolean;
  readonly timelineChanged: boolean;
  readonly mediaChanged: boolean;
  readonly songMetadataChanged: boolean;
}

export type ProjectCall = ProjectTarget &
  (
    | SavedVersionAction
    | RestoreVersionAction
    | { readonly action: "list" }
    | { readonly action: "leaveUncertain"; readonly operation?: string; readonly quit?: boolean }
    | { readonly action: "save"; readonly operation: string }
    | { readonly action: "open"; readonly id: string }
    | { readonly action: "recover" | "dismiss"; readonly id: string; readonly token: string }
    | { readonly action: "discardRecovery"; readonly id: string; readonly token: string; readonly operation: string }
    | {
        readonly action: "closeProject";
        readonly operation: string;
        readonly discard: boolean;
        readonly quit?: boolean;
      }
  );

export type ProjectResult =
  | SavedVersionList
  | SavedVersionComparison
  | RestoreVersionResult
  | { readonly kind: "list"; readonly ids: readonly string[] }
  | { readonly kind: "saved"; readonly project: ProjectStatus; readonly version: string }
  | { readonly kind: "opened"; readonly id: string | null; readonly page: Page }
  | { readonly kind: "recovery"; readonly id: string; readonly token: string; readonly hasSaved: boolean }
  | { readonly kind: "existing"; readonly id: string; readonly session: Name }
  | { readonly kind: "closed"; readonly session: Name }
  | { readonly kind: "cancelled" };

export type Change =
  | { readonly kind: "unchanged" }
  | {
      readonly kind: "edited" | "undone" | "redone";
      readonly transaction: Name;
      /** The notes and events that the edits created, in their order. */
      readonly notes: readonly Name[];
      readonly events: readonly Name[];
    };

export interface Refusal {
  /** A stable word for the kind of problem, such as "overlap". */
  readonly reason: string;
  readonly message: string;
  /** The stops that can play the requested pitch, string 1 first. */
  readonly choices: readonly Stop[];
  readonly retuneChoices?: readonly RetuneDecision[];
}

export type Reply =
  | { readonly result: "done"; readonly operation: string; readonly revision: string; readonly change: Change }
  | { readonly result: "stale"; readonly current: string }
  | { readonly result: "refused"; readonly refusal: Refusal };

export interface Submitted {
  readonly reply: Reply;
  /** Current window clipboard metadata on a beat response. Musical values stay in Rust. */
  readonly beatClipboard?: BeatClipboard | null;
  /**
   * The current score. Undo and Redo follow the changed region when their
   * receipt still describes the current revision.
   */
  readonly page: Page;
}

export interface ImportLocation {
  readonly part: number;
  readonly staff: number;
  readonly voice: number;
  readonly measure: number;
  readonly element: number;
}

export interface ImportReport {
  readonly editable: boolean;
  readonly source: {
    readonly format: "musicXml" | "mxl" | "gp5" | "gp6" | "gp7" | "gp8" | "gpFamily";
    readonly version: string | null;
    readonly displayName: string;
    readonly contentId: string;
  };
  readonly diagnostics: readonly {
    readonly severity: "fatal" | "loss";
    readonly code: string;
    readonly message: string;
    readonly location: ImportLocation | null;
    readonly reviewOnlyCause?: boolean;
  }[];
  readonly fatal: number;
  readonly losses: number;
  readonly omitted: number;
  readonly capabilities: readonly string[];
}

export type ImportStatus =
  | { readonly state: "uploading" | "parsing" }
  | { readonly state: "review"; readonly report: ImportReport }
  | { readonly state: "failed"; readonly message: string };

export interface ImportAccepted {
  readonly receipt: { readonly token: string; readonly operation: string; readonly session: Name };
  /** Null if the accepted session has since been replaced. */
  readonly page: Page | null;
}

export interface ImportSelection {
  readonly session: Name;
  readonly revision: string;
  /** Nonzero decimal u64, increasing for the life of this session. */
  readonly generation: string;
}

export interface ImportStart extends ImportSelection {
  readonly name: string;
  readonly size: number;
}

export type ImportCancel = { readonly token: string } | ImportSelection;

/** Import staging for this window. Only acceptance can change the open session. */
export interface ImportUpload {
  chunk(token: string, offset: number, data: string, signal: AbortSignal): Promise<void>;
  finish(token: string, signal: AbortSignal): Promise<void>;
  status(token: string, signal: AbortSignal): Promise<ImportStatus>;
  cancel(call: ImportCancel): Promise<void>;
}

export interface ImportPort extends ImportUpload {
  start(call: ImportStart, signal: AbortSignal): Promise<{ readonly token: string }>;
  accept(token: string, operation: string): Promise<ImportAccepted>;
}

/** The whole surface between the window and Rust. */
export interface SessionPort {
  open(score: ScoreChoice, page: PageRequest, documentOperation?: string): Promise<Page>;
  read(session: Name, page: PageRequest): Promise<Page>;
  overview?(call: OverviewCall, signal?: AbortSignal): Promise<Overview>;
  submit(intent: Intent, page: PageRequest): Promise<Submitted>;
  preview?(call: PreviewCall): Promise<Preview>;
  project?(call: ProjectCall): Promise<ProjectResult>;
  scoreExport?(call: ScoreExportCall): Promise<ScoreExportResult>;
  readonly scoreExportFolder?: ScoreExportFolder;
  readonly imports?: ImportPort;
}
