/**
 * What Rust shows of a score, and what a renderer gives back.
 *
 * Every musical value comes from the Rust session. TypeScript draws it, finds
 * it under the pointer and sends it back. It never computes a pitch, a fret, a
 * length or an onset.
 */

/** A name that Rust issued for one open session. Compare it, never read it. */
export type Name = string;

/** An exact onset or length in quarter notes, such as "7/2". Compare it, never compute with it. */
export type Exact = string;

export type NoteBase =
  "whole" | "half" | "quarter" | "eighth" | "sixteenth" | "thirtySecond" | "sixtyFourth" | "hundredTwentyEighth";

export interface WrittenValue {
  readonly base: NoteBase;
  readonly dots: number;
  readonly tuplet: { readonly actual: number; readonly normal: number } | null;
}

export interface Pitch {
  readonly step: "C" | "D" | "E" | "F" | "G" | "A" | "B";
  /** Semitones, from -2 (double flat) to 2 (double sharp). */
  readonly alteration: number;
  /** Scientific octave: middle C is C4. */
  readonly octave: number;
}

/** String 1 is the top TAB line. The fret counts from the capo. */
export interface Stop {
  readonly string: number;
  readonly fret: number;
}

export const SINGLE_NOTE_ARTICULATIONS = [
  "ghost",
  "naturalHarmonic",
  "artificialHarmonic",
  "tremoloEighth",
  "tremoloSixteenth",
  "tremoloThirtySecond",
] as const;
export type SingleNoteArticulation = (typeof SINGLE_NOTE_ARTICULATIONS)[number];
export type FrettedArticulation = "dead" | "staccato" | "accent" | "heavyAccent" | "tenuto" | SingleNoteArticulation;

/** The actual harmonic attack and the relative fret at which to touch the string. */
export interface HarmonicView {
  readonly key: number;
  readonly touch: number;
}
export type FrettedVibrato = "slight" | "wide";
export type PickStroke = "up" | "down";

export function isPickStroke(value: unknown): value is PickStroke {
  return value === "up" || value === "down";
}

/** From 0% to 100% of the performed note, with one height step per 50 cents. */
export type Bend = readonly (readonly [time: number, height: number])[];

export function isBend(value: unknown): value is Bend {
  if (!Array.isArray(value) || value.length < 2 || value.length > 4) return false;
  let previousTime = -1;
  let raised = false;
  for (const point of value) {
    if (!Array.isArray(point) || point.length !== 2) return false;
    const [time, height] = point;
    if (
      typeof time !== "number" ||
      !Number.isInteger(time) ||
      (previousTime === -1 && time !== 0) ||
      time <= previousTime ||
      time > 100 ||
      typeof height !== "number" ||
      !Number.isInteger(height) ||
      height < 0 ||
      height > 12
    ) {
      return false;
    }
    previousTime = time;
    raised ||= height > 0;
  }
  return previousTime === 100 && raised;
}

export const TRANSITION_KINDS = ["shiftSlide", "legatoSlide", "hammerOn", "pullOff"] as const;
export type TransitionKind = (typeof TRANSITION_KINDS)[number];

export function isTransitionKind(value: unknown): value is TransitionKind {
  return TRANSITION_KINDS.some((kind) => kind === value);
}

export interface TransitionLink {
  readonly note: Name;
  readonly kind: TransitionKind;
  /** Present only when the partner is outside the window. Direction is from source to destination. */
  readonly ascending?: boolean;
}

export interface TransitionCandidate {
  readonly note: Name;
  readonly ascending: boolean;
  /** The target is just beyond the right edge of the window. */
  readonly clipped?: true;
}

export interface NoteView {
  readonly note: Name;
  /** What the staff shows. Null for percussion. */
  readonly written: Pitch | null;
  /** The base sounding pitch. Null for percussion. A harmonic supplies its actual attack key separately. */
  readonly sounding: Pitch | null;
  readonly midi: number | null;
  /** Present only for a valid natural or artificial harmonic. */
  readonly harmonic?: HarmonicView;
  /** Null for every instrument without frets. */
  readonly stop: Stop | null;
  /** The selected technique of this fretted tone. An absent value means off. */
  readonly letRing?: boolean;
  readonly palmMute?: boolean;
  /** The articulation of this fretted tone. An absent value means off. */
  readonly articulation?: FrettedArticulation;
  /** Written vibrato of this fretted tone. An absent value means off. */
  readonly vibrato?: FrettedVibrato;
  /** Authored pitch contour of this fretted tone. An absent value means off. */
  readonly bend?: Bend;
  /** Existing tie endpoints, which may be outside the projected window. */
  readonly tieFrom?: Name;
  readonly tieTo?: Name;
  /** This tone belongs to a tie whose directional links are both hidden in this projection. */
  readonly tieEndpoint?: true;
  /** The next tone available for a new tie from this tone. */
  readonly tieCandidate?: Name;
  /** MusicXML export requires a matching written pitch and stop on this tie. */
  readonly tieMusicXmlIncomingLimited?: true;
  readonly tieMusicXmlOutgoingLimited?: true;
  /** Existing transition partners, which may be just outside the projected window. */
  readonly transitionFrom?: TransitionLink;
  readonly transitionTo?: TransitionLink;
  /** Host-issued target in this visible lane, including replacement of an existing transition. */
  readonly transitionCandidate?: TransitionCandidate;
  /** The name of the drum sound. Null for pitched notes. */
  readonly percussion: string | null;
  /** Playability findings in plain words. The music stays as it is. */
  readonly diagnostics: readonly string[];
}

/** One rhythmic place in a voice, in the order of time. */
export type Cell =
  | {
      readonly kind: "notes";
      readonly event: Name;
      readonly onset: Exact;
      readonly value: WrittenValue;
      readonly notes: readonly NoteView[];
      /** Written tremolo-bar vibrato of the whole attack. An absent value means off. */
      readonly tremoloBarVibrato?: FrettedVibrato;
      /** Written picking direction of the whole attack. */
      readonly pickStroke?: PickStroke;
      /** Literal instruction of the whole attack. */
      readonly beatText?: string;
    }
  | { readonly kind: "rest"; readonly event: Name; readonly onset: Exact; readonly value: WrittenValue }
  /** Empty time. It keeps room on the page and stands for nothing in the project. */
  | { readonly kind: "space"; readonly onset: Exact; readonly value: WrittenValue };

export type Clef = "treble" | "bass" | "alto" | "tenor" | "trebleOctaveDown" | "bassOctaveDown" | "percussion";

export type DynamicLevel = "ppp" | "pp" | "p" | "mp" | "mf" | "f" | "ff" | "fff";

/** A dynamic written at an exact position in this bar. */
export interface DynamicMark {
  readonly onset: Exact;
  /** Null for a staff-wide mark. */
  readonly voice: number | null;
  readonly level: DynamicLevel;
}

/** One bar of one staff. */
export interface BarView {
  readonly measure: Name;
  readonly clef: Clef;
  /** The written key: sharps above zero, flats below. */
  readonly writtenKey: number;
  /** Local authoring capability for a complete regular measure on the shared grid. */
  readonly meterEdit?: "full" | "equalLength";
  readonly keyEdit?: true;
  readonly clefEdit?: true;
  /** A written change at this bar's downbeat, even when it equals the previous value. */
  readonly explicitKey?: true;
  readonly explicitClef?: true;
  /** The previous effective context, only for a removable explicit change beyond bar 1. */
  readonly inheritedKey?: number;
  readonly inheritedClef?: Clef;
  /**
   * The written pitch of each place on the staff under this key, from low to
   * high. Place 0 is the bottom line, 1 the space above it.
   */
  readonly ladder: readonly { readonly place: number; readonly pitch: Pitch }[];
  readonly voices: readonly {
    readonly voice: number;
    readonly cells: readonly Cell[];
    /** Number of projected cells before sending. May be absent in render-only data. */
    readonly cellCount?: number;
    /** Result of the Rust gap projection. An absent value gives no completion evidence. */
    readonly hasGap?: boolean;
  }[];
  /** Explicit marks, including marks without a note attack. Absent when unmarked. */
  readonly dynamics?: readonly DynamicMark[];
}

export interface StaffView {
  readonly staff: Name;
  /** One entry for each measure of the window, in the same order. */
  readonly bars: readonly BarView[];
}

export type Instrument =
  | {
      readonly kind: "fretted";
      /** Present for an instrument explicitly declared as an electric guitar. */
      readonly electricGuitar?: boolean;
      /** Present only for the exact standard four-string bass assignment. */
      readonly standardBass?: true;
      /** String 1 first. The pitches sound without the capo. */
      readonly strings: readonly { readonly string: number; readonly open: Pitch; readonly midi: number }[];
      readonly capo: number;
      readonly highestFret: number;
    }
  | { readonly kind: "pitched" }
  | { readonly kind: "percussion" };

const BASS_OPEN_STRINGS = [
  { step: "G", octave: 2, midi: 43 },
  { step: "D", octave: 2, midi: 38 },
  { step: "A", octave: 1, midi: 33 },
  { step: "E", octave: 1, midi: 28 },
] as const;

/** The tag attests to the host's transposition and the projected setup must agree. */
export function isStandardBass(
  instrument: Instrument | undefined,
): instrument is Extract<Instrument, { kind: "fretted" }> & { readonly standardBass: true } {
  if (
    instrument?.kind !== "fretted" ||
    instrument.standardBass !== true ||
    "electricGuitar" in instrument ||
    instrument.capo !== 0 ||
    instrument.highestFret !== 20 ||
    !Array.isArray(instrument.strings) ||
    instrument.strings.length !== BASS_OPEN_STRINGS.length
  ) {
    return false;
  }
  return BASS_OPEN_STRINGS.every(({ step, octave, midi }, index) => {
    const string = instrument.strings[index];
    return (
      string?.string === index + 1 &&
      string.midi === midi &&
      string.open?.step === step &&
      string.open.octave === octave &&
      string.open.alteration === 0
    );
  });
}

/** An instrument without a bass claim is valid here but grants no bass authority. */
export function hasValidStandardBassClaim(instrument: Instrument): boolean {
  return (
    typeof instrument === "object" &&
    instrument !== null &&
    (!("standardBass" in instrument) || isStandardBass(instrument))
  );
}

export interface PartView {
  readonly part: Name;
  readonly instrument: Instrument;
  readonly staves: readonly StaffView[];
}

export interface MeasureHead {
  readonly measure: Name;
  /** The bar number, counted from 1 in the whole score. */
  readonly number: number;
  readonly meter: { readonly beats: number; readonly unit: number } | null;
  /** The actual length when this bar is shown as the source of a cross-bar relation. */
  readonly actualLength?: Exact;
  readonly section?: string;
}

/** A complete repeat group, in one-based written bar numbers. */
export type RepeatSection =
  | {
      readonly kind: "counted";
      readonly start: number;
      readonly end: number;
      /** Total plays, including the first pass. */
      readonly times: number;
    }
  | {
      readonly kind: "alternate";
      readonly start: number;
      readonly first: number;
      readonly second: number;
      readonly last: number;
    };

/** A run of measures at one revision. */
export interface ScoreWindow {
  readonly session: Name;
  /** A decimal u64, so it may not fit a JavaScript number. */
  readonly revision: string;
  readonly measureCount: number;
  readonly measures: readonly MeasureHead[];
  readonly parts: readonly PartView[];
  /** Existing ties can be shown when playback order prevents local tie edits. */
  readonly tieEditingUnavailable?: boolean;
  /** Complete, disjoint groups intersecting this window, with their original extents. */
  readonly repeatSections?: readonly RepeatSection[];
  /** The project supports the local whole-section edit. */
  readonly repeatEditing?: true;
  /** Canonical repeats or another nonlinear form, even when this window shows no repeat signs. */
  readonly nonlinearForm?: "repeat" | "other";
}

// What a renderer gives back. Lengths are CSS pixels inside the drawing.

export type View = "staff" | "tab";

export interface Box {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

/** One visible rectangle of a note. A fretted note has one in each view. */
export interface NoteBox {
  readonly note: Name;
  readonly event: Name;
  readonly view: View;
  readonly box: Box;
}

/** The column of one cell. */
export interface CellBox {
  readonly staff: Name;
  readonly voice: number;
  readonly measure: Name;
  /** The index of the cell in its voice and bar. */
  readonly index: number;
  readonly onset: Exact;
  /** Null for empty time. */
  readonly event: Name | null;
  /** The line on which the notes of this cell are centered. */
  readonly x: number;
  /** Where the next cell or the bar line begins. */
  readonly end: number;
  /** Measured body and dot rectangles of an explicit written rest, when painted. */
  readonly restInk?: readonly { readonly view: View; readonly box: Box }[];
}

/** The lines of one bar in one view. */
export interface LinesBox {
  readonly staff: Name;
  readonly measure: Name;
  readonly view: View;
  readonly left: number;
  readonly right: number;
  /** The vertical position of the top line. String 1 is the top line of a tab. */
  readonly top: number;
  /** The distance between two lines. */
  readonly gap: number;
  readonly count: number;
  /** Upper and lower edges of reserved ledger areas, in the same coordinates as top. */
  readonly highestLedger?: number;
  readonly lowestLedger?: number;
}

export interface Geometry {
  readonly notes: readonly NoteBox[];
  readonly cells: readonly CellBox[];
  readonly lines: readonly LinesBox[];
}

/** A finished drawing that is not on the page yet. */
export interface Layout {
  readonly width: number;
  readonly height: number;
  readonly pieces: readonly { readonly box: Box; readonly svg: string }[];
  readonly geometry: Geometry;
}

/** Engraving focus for one numbered editing lane on a guitar staff. */
export interface VoiceFocus {
  readonly staff: Name;
  readonly voice: number;
}

export interface LayoutRequest {
  readonly score: ScoreWindow;
  readonly width: number;
  /** 1 is the normal size. */
  readonly scale: number;
  readonly voiceFocus?: VoiceFocus;
}

/** The replaceable part: alphaTab today, another engraver if the evidence says so. */
export interface Renderer {
  /** Lays out one window without touching the page. */
  layout(request: LayoutRequest): Promise<Layout>;
  dispose(): void;
}
