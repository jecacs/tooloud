import { model, type Settings } from "@coderline/alphatab/core";
import { validScoreBends } from "./bend-projection.ts";
import type {
  BarView,
  Cell,
  Clef,
  DynamicLevel,
  Exact,
  Instrument,
  NoteBase,
  NoteView,
  Pitch,
  ScoreWindow,
  StaffView,
  WrittenValue,
} from "./contract.ts";
import { isStandardBass } from "./contract.ts";
import { isSingleNoteArticulation, validScoreFrettedTechniques } from "./fretted-techniques.ts";
import { type EndingBar, writeRepeatSigns } from "./repeat-ink.ts";
import { validRepeatProjection } from "./repeat-projection.ts";
import { FretRows, fretLabel } from "./rows.ts";
import { mutedInk, restInkKey, type VoiceInk } from "./voice-ink.ts";

/** One bar of one staff, with the alphaTab beat that stands for each cell. */
export interface DrawnBar {
  readonly staff: StaffView;
  readonly bar: BarView;
  readonly ledger: LedgerRoom | null;
  /** By voice, then by cell, in the order of the bar view. */
  readonly beats: readonly (readonly model.Beat[])[];
}

/** Reserved ledger room, in staff spaces measured outwards from the outer lines. */
interface LedgerRoom {
  readonly above: number;
  readonly below: number;
}

/** An alphaTab score and the way back from its objects to the window. */
export interface Drawing {
  readonly score: model.Score;
  /** The number of bars to draw. The rest only tells alphaTab how long the score is. */
  readonly barCount: number;
  readonly bars: ReadonlyMap<model.Bar, DrawnBar>;
  readonly notes: ReadonlyMap<model.Note, { readonly view: NoteView; readonly event: string }>;
  /** The numbers that share a string. */
  readonly rows: FretRows;
  /** Literal one-line labels keyed by the generated marker IDs of this window. */
  readonly sectionLabels: ReadonlyMap<string, string>;
  /** Literal instructions keyed by generated attack labels for this drawing. */
  readonly beatLabels: ReadonlyMap<string, string>;
  readonly endings: ReadonlyMap<model.MasterBar, EndingBar>;
}

/**
 * A note that shows the pitch and the fret that Rust sent.
 *
 * alphaTab places a head by a number, the forced accidental and the key. For a
 * fretted note it would derive that number from the tuning. Rust has spelled
 * the pitch already, so the number here only carries the spelling.
 */
class WrittenNote extends model.Note {
  readonly #number: number;

  constructor(written: Pitch) {
    super();
    // Twelve numbers for each octave, C4 at 60.
    this.#number = (written.octave + 1) * 12 + STEPS[written.step] + written.alteration;
    this.accidentalMode = ACCIDENTALS[written.alteration] ?? model.NoteAccidentalMode.Default;
  }

  /** Orders the heads of a chord. */
  override get realValue(): number {
    return this.#number;
  }

  /** Places the head. */
  override get displayValue(): number {
    return this.#number;
  }
}

/** alphaTab gives no place to the beats of an empty voice, but a caret needs one. */
class RoomyVoice extends model.Voice {
  override get isEmpty(): boolean {
    return false;
  }
}

/** Stems and rests make way for a second voice only where that voice has music. */
class SharedBar extends model.Bar {
  override get isMultiVoice(): boolean {
    return this.voices.filter((voice) => voice.beats.some((beat) => !beat.isEmpty)).length > 1;
  }
}

/** Builds the alphaTab score of a window. No file format is involved. */
export function buildDrawing(window: ScoreWindow, settings: Settings, ink?: VoiceInk): Drawing {
  if (!validScoreFrettedTechniques(window)) throw new Error("The score has an invalid fretted technique.");
  if (!validScoreBends(window)) throw new Error("The score has an invalid bend.");
  if (!validRepeatProjection(window)) throw new Error("The score has an invalid repeat projection.");
  // alphaTab numbers its beats and writes the numbers into the drawing. They
  // start again here, so the same window always gives the same drawing.
  model.Score.resetIds();
  const bars = new Map<model.Bar, DrawnBar>();
  const notes = new Map<model.Note, { view: NoteView; event: string }>();
  const rows = new FretRows();
  const sectionLabels = new Map<string, string>();
  const instructions: { beat: model.Beat; text: string }[] = [];
  const score = new model.Score();
  quiet(score.stylesheet);

  const masterBars = window.measures.map((head, index) => {
    const masterBar = new model.MasterBar();
    masterBar.customBarNumber = head.number;
    if (head.section) {
      const markerId = `tl-section-${index}`;
      sectionLabels.set(markerId, head.section);
      masterBar.section = new model.Section();
      masterBar.section.text = markerId;
    }
    const { beats, unit } = head.meter ?? NO_METER;
    masterBar.timeSignatureNumerator = beats;
    masterBar.timeSignatureDenominator = unit;
    return masterBar;
  });
  const endings = writeRepeatSigns(window, masterBars);
  for (const masterBar of masterBars) score.addMasterBar(masterBar);
  // alphaTab shows its attribution in every score of more than ten bars. A
  // window hides the length of the score, so more bars after it restore that. They are never drawn.
  const barCount = window.measures.length;
  while (score.masterBars.length < Math.min(window.measureCount, ATTRIBUTED_BAR_COUNT)) {
    score.addMasterBar(new model.MasterBar());
  }

  for (const part of window.parts) {
    const track = new model.Track();
    track.percussionArticulations = [UNKNOWN_DRUM];
    score.addTrack(track);
    for (const staffView of part.staves) {
      const staff = buildStaff(part.instrument);
      track.addStaff(staff);
      for (const [index, view] of staffView.bars.entries()) {
        const bar = new SharedBar();
        staff.addBar(bar);
        dressBar(bar, view, window, index);
        const dynamics = dynamicsByVoice(view.dynamics);
        const staffDynamics = dynamics?.get(null);
        const beats = view.voices.map((voiceView) => {
          const voice = new RoomyVoice();
          bar.addVoice(voice);
          const subdued = mutedInk(ink, staffView.staff, voiceView.voice);
          if (subdued) {
            voice.style = new model.VoiceStyle();
            voice.style.colors.set(model.VoiceSubElement.Glyphs, subdued.dim);
          }
          const voiceDynamics = dynamics?.get(voiceView.voice);
          let exactSpaceGrid: boolean | undefined;
          const built = voiceView.cells.map((cell) => {
            const beat = buildBeat(cell, part.instrument, notes);
            voice.addBeat(beat);
            if (cell.kind === "notes" && cell.beatText) instructions.push({ beat, text: cell.beatText });
            if (dynamics && !beat.isRest) {
              const voiceLevel = voiceDynamics?.get(cell.onset);
              const level = voiceLevel ?? staffDynamics?.get(cell.onset);
              if (level !== undefined) {
                beat.dynamics = DYNAMICS[level];
                beat.showDynamics = true;
                // A staff-wide glyph belongs to just one eligible attack across the voices.
                if (voiceLevel === undefined) {
                  staffDynamics?.delete(cell.onset);
                  if (subdued) {
                    beat.style = new model.BeatStyle();
                    beat.style.colors.set(model.BeatSubElement.Effects, subdued.sharedDynamic);
                  }
                }
              }
            }
            if (cell.kind === "space" && cell.value.tuplet) {
              const steps = spaceGridSteps(cell.value.tuplet);
              const hasHalfTick = steps % 2 === 1;
              // Check the whole lane once before retaining any half tick.
              if (hasHalfTick) exactSpaceGrid ??= canUseExactSpaces(voiceView.cells);
              if (hasHalfTick && exactSpaceGrid) {
                beat.overrideDisplayDuration = steps * 2.5;
              } else {
                // alphaTab truncates to MIDI ticks. A shorter gap still needs a column.
                beat.updateDurations();
                if (beat.displayDuration === 0) beat.overrideDisplayDuration = 1;
              }
            }
            return beat;
          });
          // alphaTab cannot chain a voice without beats.
          if (built.length === 0) voice.addBeat(emptyBeat());
          return built;
        });
        // Nor can it draw a bar without voices.
        if (view.voices.length === 0) bar.addVoice(blankVoice());
        for (const row of stringRows(view, beats)) {
          const first = row[0];
          if (row.length === 1 && first && !isSingleNoteArticulation(notes.get(first)?.view.articulation)) continue;
          rows.add(
            row,
            row.map((tone) => fretLabel(tone, notes.get(tone)?.view)),
          );
        }
        bars.set(bar, { staff: staffView, bar: view, beats, ledger: ledgerRoom(view, part.instrument) });
      }
    }
  }
  score.finish(settings);
  const beatLabels = new Map<string, string>();
  for (const [index, { beat, text }] of instructions.entries()) {
    // Beat finishing interprets some strings as technique instructions. Only the renderer gets a label ID.
    beat.text = `tl-beat-text-${index}`;
    beatLabels.set(beat.text, text);
  }
  if (ink) {
    const main = settings.display.resources.mainGlyphColor;
    for (const [bar, drawn] of bars) {
      if (drawn.staff.staff === ink.focus.staff) preserveSharedInk(drawn, bar.isMultiVoice, ink.focus.voice, main);
    }
  }
  keepLetRingOnNotes(bars.keys());
  keepNotesOnTheBeat(bars.values());
  return { score, barCount, bars, notes, rows, sectionLabels, beatLabels, endings };
}

function preserveSharedInk(drawn: DrawnBar, isMultiVoice: boolean, active: number, main: model.Color): void {
  const { voices } = drawn.bar;
  const index = voices.findIndex(({ voice }) => voice === active);
  const selected = voices[index];
  const selectedBeats = drawn.beats[index];
  if (!selected || !selectedBeats) return;

  const rests = new Set<string>();
  const spellings = new Set<string>();
  const spellingAt = (onset: Exact, { step, octave, alteration }: Pitch) => `${onset}:${step}${octave}:${alteration}`;
  for (const [i, cell] of selected.cells.entries()) {
    const beat = selectedBeats[i];
    if (cell.kind === "rest" && beat && isMultiVoice) {
      // In alphaTab 1.9 a rest can coalesce only at the same rendered tick.
      rests.add(`${beat.playbackStart}:${restInkKey(cell.onset, beat)}`);
    } else if (cell.kind === "notes") {
      for (const { written } of cell.notes) {
        if (written) spellings.add(spellingAt(cell.onset, written));
      }
    }
  }

  for (const [lane, { voice, cells }] of voices.entries()) {
    if (voice === active) continue;
    for (const [i, cell] of cells.entries()) {
      const beat = drawn.beats[lane]?.[i];
      if (!beat) continue;
      if (cell.kind === "rest" && rests.has(`${beat.displayStart}:${restInkKey(cell.onset, beat)}`)) {
        beat.style ??= new model.BeatStyle();
        beat.style.colors.set(model.BeatSubElement.StandardNotationRests, main);
        beat.style.colors.set(model.BeatSubElement.StandardNotationEffects, main); // Rest dots
      } else if (cell.kind === "notes") {
        for (const [j, { written }] of cell.notes.entries()) {
          const note = beat.notes[j];
          if (!note || !written || !spellings.has(spellingAt(cell.onset, written))) continue;
          // The renderer can print either copy's accidental. Preserve the existing head style.
          note.style ??= new model.NoteStyle();
          note.style.colors.set(model.NoteSubElement.StandardNotationAccidentals, main);
        }
      }
    }
  }
}

/** At the edge of a place a click is half a diatonic step from its center. */
const HALF_PLACE = 0.25;
const TOP_PLACE = 8;
/** Diatonic heights of each bottom staff line, counting from C0. */
const BOTTOM_LINE: Readonly<Record<Clef, number | undefined>> = {
  treble: 30,
  trebleOctaveDown: 30,
  bass: 18,
  bassOctaveDown: 18,
  alto: 24,
  tenor: 22,
  percussion: undefined,
};
const DIATONIC_STEPS = "CDEFGAB";

function writtenHeight({ step, octave }: Pitch): number {
  return 7 * octave + DIATONIC_STEPS.indexOf(step);
}

function ledgerRoom({ clef, ladder, voices, writtenKey }: BarView, instrument: Instrument): LedgerRoom | null {
  const bottom = BOTTOM_LINE[clef];
  if (
    bottom === undefined ||
    instrument.kind !== "fretted" ||
    (!instrument.electricGuitar && !isStandardBass(instrument))
  ) {
    return null;
  }
  let low = 0;
  let high = TOP_PLACE;
  const include = (place: number) => {
    low = Math.min(low, place);
    high = Math.max(high, place);
  };
  if (ladder.length) {
    for (const { place } of ladder) include(place);
  } else {
    // Both supported profiles sound an octave down. Tuning gives bounds without a ladder.
    // Keep the open spelling and estimate the positions of other chromatic pitches from the key.
    const { capo, highestFret } = instrument;
    for (const { open, midi } of instrument.strings) {
      include((capo === 0 ? writtenHeight(open) + 7 : chromaticHeight(midi + capo + 12, writtenKey)) - bottom);
      const end =
        highestFret % 12 === 0
          ? writtenHeight(open) + (1 + highestFret / 12) * 7
          : chromaticHeight(midi + highestFret + 12, writtenKey);
      include(end - bottom);
    }
  }
  for (const { cells } of voices) {
    for (const cell of cells) {
      if (cell.kind !== "notes") continue;
      for (const { written } of cell.notes) {
        if (written) include(writtenHeight(written) - bottom);
      }
    }
  }
  // B♯-2 and A𝄫9 are the outer spellings at written MIDI 0 and 127.
  const firstPlace = writtenHeight({ step: "B", octave: -2, alteration: 1 }) - bottom;
  const lastPlace = writtenHeight({ step: "A", octave: 9, alteration: -2 }) - bottom;
  const above = high > TOP_PLACE ? (Math.min(high, lastPlace) - TOP_PLACE) / 2 + HALF_PLACE : 0;
  // The existing six-string spacing already keeps written E3 clear of string 1.
  const below = low < -7 ? -Math.max(low, firstPlace) / 2 + HALF_PLACE : 0;
  return { above, below };
}

function chromaticHeight(midi: number, key: number): number {
  const steps = key < 0 ? "011223445566" : "001123344556";
  return (Math.floor(midi / 12) - 1) * 7 + Number(steps[midi % 12]);
}

function dynamicsByVoice(marks: BarView["dynamics"]): Map<number | null, Map<Exact, DynamicLevel>> | undefined {
  if (!marks?.length) return;
  const scopes = new Map<number | null, Map<Exact, DynamicLevel>>();
  for (const { onset, voice, level } of marks) {
    const onsets = scopes.get(voice) ?? new Map<Exact, DynamicLevel>();
    onsets.set(onset, level);
    scopes.set(voice, onsets);
  }
  return scopes;
}

/** Finds the notes of a bar, in any of its voices, that begin on one string at one time. */
function stringRows({ voices }: BarView, beats: DrawnBar["beats"]): model.Note[][] {
  const strings = new Map<string, model.Note[]>();
  for (const [voice, { cells }] of voices.entries()) {
    for (const [index, { onset }] of cells.entries()) {
      for (const note of beats[voice]?.[index]?.notes ?? []) {
        if (!note.isStringed) continue;
        const place = `${onset} ${note.string}`;
        strings.set(place, [...(strings.get(place) ?? []), note]);
      }
    }
  }
  return [...strings.values()];
}

const ATTRIBUTED_BAR_COUNT = 11;

/** Differs from every real meter, so the next real one is printed again. */
const NO_METER = { beats: 255, unit: 4 };

/** alphaTab carries beat effects into following rests and spaces. Silence ends this mark. */
function keepLetRingOnNotes(bars: Iterable<model.Bar>): void {
  for (const { voices } of bars) {
    for (const { beats } of voices) {
      for (const beat of beats) {
        if (beat.isRest) beat.isLetRing = false;
      }
    }
  }
}

/**
 * alphaTab centers whatever fills a whole bar. That is right for a rest, but a
 * note has to stay on its beat. One tick less, which nobody can see, is enough.
 */
function keepNotesOnTheBeat(bars: Iterable<DrawnBar>): void {
  for (const { bar, beats } of bars) {
    for (const [voice, { cells }] of bar.voices.entries()) {
      const only = beats[voice]?.[0];
      if (only && cells.length === 1 && cells[0]?.kind !== "rest") only.displayDuration -= 1;
    }
  }
}

function quiet(stylesheet: model.RenderStylesheet): void {
  stylesheet.hideDynamics = false;
  stylesheet.globalDisplayTuning = false;
  stylesheet.singleTrackTrackNamePolicy = model.TrackNamePolicy.Hidden;
  stylesheet.multiTrackTrackNamePolicy = model.TrackNamePolicy.Hidden;
}

function buildStaff(instrument: Instrument): model.Staff {
  const staff = new model.Staff();
  staff.isPercussion = instrument.kind === "percussion";
  staff.showTablature = instrument.kind === "fretted";
  if (instrument.kind === "fretted") {
    staff.stringTuning = new model.Tuning(
      "",
      instrument.strings.map((string) => string.midi),
      false,
    );
  }
  return staff;
}

function dressBar(bar: model.Bar, view: BarView, window: ScoreWindow, index: number): void {
  const [clef, ottava] = CLEFS[view.clef];
  bar.clef = clef;
  bar.clefOttava = ottava;
  bar.keySignature = view.writtenKey;
  const head = window.measures[index];
  if (!head?.meter) {
    bar.scoreDisplay = { timeSignature: { isVisible: false } };
    bar.tabDisplay = { timeSignature: { isVisible: false } };
  }
  // A page edge gets a regular barline unless it is an actual repeat or score end.
  const closes = bar.masterBar.isRepeatEnd || head?.number === window.measureCount;
  bar.barLineRight = closes ? model.BarLineStyle.LightHeavy : model.BarLineStyle.Regular;
}

type Tuplet = NonNullable<WrittenValue["tuplet"]>;

function isTriplet({ actual, normal }: Tuplet): boolean {
  return actual === 3 && normal === 2;
}

/** At 960 ticks per quarter, a 128th spans twelve 2.5-tick steps. */
function spaceGridSteps({ actual, normal }: Tuplet): number {
  if (normal <= 0 || normal >= actual) return 0;
  const steps = (12 * normal) / actual;
  return Number.isInteger(steps) && steps >= 1 && steps <= 11 ? steps : 0;
}

const GRID_STEPS_PER_QUARTER = 384;

function cellGridSteps({ kind, value }: Cell): number {
  const { base, dots, tuplet } = value;
  if (kind === "space") {
    if (dots !== 0) return 0;
    if (tuplet) return base === "hundredTwentyEighth" ? spaceGridSteps(tuplet) : 0;
  }
  if (!Number.isInteger(dots) || dots < 0 || dots > 2 || (tuplet && !isTriplet(tuplet))) return 0;
  const baseSteps = (4 * GRID_STEPS_PER_QUARTER) / DURATIONS[base];
  const writtenSteps = baseSteps * (2 - 0.5 ** dots);
  return tuplet ? (writtenSteps * 2) / 3 : writtenSteps;
}

/** Formats an independently accumulated origin in the projection's reduced notation. */
function gridOrigin(steps: number): string {
  let divisor = GRID_STEPS_PER_QUARTER;
  let remainder = steps;
  while (remainder !== 0) [divisor, remainder] = [remainder, divisor % remainder];
  const numerator = steps / divisor;
  const denominator = GRID_STEPS_PER_QUARTER / divisor;
  return denominator === 1 ? String(numerator) : `${numerator}/${denominator}`;
}

/** Exact spacers need a plain double-dotted 128th and a whole lane on the written grid. */
function canUseExactSpaces(cells: readonly Cell[]): boolean {
  let hasPlainDoubleDotted128th = false;
  let origin = 0;
  for (const cell of cells) {
    // An ordinary 128th space can be a placeholder for a different length.
    // Compare the opaque origin to the position implied by the typed values.
    if (cell.onset !== gridOrigin(origin)) return false;
    const steps = cellGridSteps(cell);
    if (!Number.isSafeInteger(steps) || steps <= 0) return false;
    origin += steps;
    const { base, dots, tuplet } = cell.value;
    if (cell.kind !== "space" && base === "hundredTwentyEighth" && dots === 2 && !tuplet) {
      hasPlainDoubleDotted128th = true;
    }
  }
  return hasPlainDoubleDotted128th;
}

function buildBeat(
  cell: Cell,
  instrument: Instrument,
  notes: Map<model.Note, { view: NoteView; event: string }>,
): model.Beat {
  const beat = new model.Beat();
  // Leaving this unset lets alphaTab infer a glyph at the first note of a window.
  beat.showDynamics = false;
  const { base, dots, tuplet } = cell.value;
  beat.duration = DURATIONS[base];
  beat.dots = dots;
  if (tuplet) {
    beat.tupletNumerator = tuplet.actual;
    beat.tupletDenominator = tuplet.normal;
  }
  if (cell.kind !== "space" && base === "hundredTwentyEighth" && dots === 2) {
    // At alphaTab's pinned 960 ticks per quarter, 7/128 and 7/192 quarters
    // take 52.5 and 35 ticks. Its dot arithmetic truncates them to 51 and 34.
    if (!tuplet) beat.overrideDisplayDuration = 52.5;
    else if (isTriplet(tuplet)) beat.overrideDisplayDuration = 35;
  }
  if (cell.kind === "space") beat.isEmpty = true;
  if (cell.kind === "notes") {
    if (cell.tremoloBarVibrato === "slight") beat.vibrato = model.VibratoType.Slight;
    if (cell.tremoloBarVibrato === "wide") beat.vibrato = model.VibratoType.Wide;
    if (cell.pickStroke === "up") beat.pickStroke = model.PickStroke.Up;
    if (cell.pickStroke === "down") beat.pickStroke = model.PickStroke.Down;
    for (const view of cell.notes) {
      const note = buildNote(view, instrument, beat.duration);
      beat.addNote(note);
      notes.set(note, { view, event: cell.event });
    }
  }
  return beat;
}

function buildNote(view: NoteView, instrument: Instrument, duration: model.Duration): model.Note {
  const note = view.written ? new WrittenNote(view.written) : new model.Note();
  if (view.stop && instrument.kind === "fretted") {
    // alphaTab counts the strings from the lowest one.
    note.string = instrument.strings.length - view.stop.string + 1;
    note.fret = view.stop.fret;
    note.isLetRing = view.letRing === true;
    note.isPalmMute = view.palmMute === true;
    if (view.vibrato === "slight") note.vibrato = model.VibratoType.Slight;
    if (view.vibrato === "wide") note.vibrato = model.VibratoType.Wide;
    switch (view.articulation) {
      case "naturalHarmonic":
        note.style = new model.NoteStyle();
        note.style.noteHead =
          duration <= model.Duration.Half
            ? model.MusicFontSymbol.NoteheadDiamondWhiteWide
            : model.MusicFontSymbol.NoteheadDiamondBlackWide;
        break;
      case "dead":
        note.isDead = true;
        break;
      case "staccato":
        note.isStaccato = true;
        break;
      case "accent":
        note.accentuated = model.AccentuationType.Normal;
        break;
      case "heavyAccent":
        note.accentuated = model.AccentuationType.Heavy;
        break;
      case "tenuto":
        note.accentuated = model.AccentuationType.Tenuto;
        break;
    }
  }
  if (instrument.kind === "percussion") {
    note.percussionArticulation = isGeneralMidiDrum(view.midi) ? view.midi : UNKNOWN_DRUM.id;
  }
  return note;
}

/** alphaTab knows the head and the staff place of each drum of the General MIDI map. */
function isGeneralMidiDrum(midi: number | null): midi is number {
  return midi !== null && midi >= 35 && midi <= 81;
}

function emptyBeat(): model.Beat {
  const beat = new model.Beat();
  beat.isEmpty = true;
  beat.showDynamics = false;
  return beat;
}

function blankVoice(): model.Voice {
  const voice = new model.Voice();
  voice.addBeat(emptyBeat());
  return voice;
}

/** An ordinary head on the middle line. */
const UNKNOWN_DRUM = new model.InstrumentArticulation(
  "",
  4,
  0,
  model.MusicFontSymbol.NoteheadBlack,
  model.MusicFontSymbol.NoteheadHalf,
  model.MusicFontSymbol.NoteheadWhole,
);

const STEPS: Readonly<Record<Pitch["step"], number>> = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 };

const ACCIDENTALS: Readonly<Record<number, model.NoteAccidentalMode>> = {
  [-2]: model.NoteAccidentalMode.ForceDoubleFlat,
  [-1]: model.NoteAccidentalMode.ForceFlat,
  0: model.NoteAccidentalMode.ForceNatural,
  1: model.NoteAccidentalMode.ForceSharp,
  2: model.NoteAccidentalMode.ForceDoubleSharp,
};

const DURATIONS: Readonly<Record<NoteBase, model.Duration>> = {
  whole: model.Duration.Whole,
  half: model.Duration.Half,
  quarter: model.Duration.Quarter,
  eighth: model.Duration.Eighth,
  sixteenth: model.Duration.Sixteenth,
  thirtySecond: model.Duration.ThirtySecond,
  sixtyFourth: model.Duration.SixtyFourth,
  hundredTwentyEighth: model.Duration.OneHundredTwentyEighth,
};

const DYNAMICS: Readonly<Record<DynamicLevel, model.DynamicValue>> = {
  ppp: model.DynamicValue.PPP,
  pp: model.DynamicValue.PP,
  p: model.DynamicValue.P,
  mp: model.DynamicValue.MP,
  mf: model.DynamicValue.MF,
  f: model.DynamicValue.F,
  ff: model.DynamicValue.FF,
  fff: model.DynamicValue.FFF,
};

const CLEFS: Readonly<Record<Clef, readonly [model.Clef, model.Ottavia]>> = {
  treble: [model.Clef.G2, model.Ottavia.Regular],
  bass: [model.Clef.F4, model.Ottavia.Regular],
  alto: [model.Clef.C3, model.Ottavia.Regular],
  tenor: [model.Clef.C4, model.Ottavia.Regular],
  trebleOctaveDown: [model.Clef.G2, model.Ottavia._8vb],
  bassOctaveDown: [model.Clef.F4, model.Ottavia._8vb],
  percussion: [model.Clef.Neutral, model.Ottavia.Regular],
};
