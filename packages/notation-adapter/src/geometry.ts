import type { model, rendering, Settings } from "@coderline/alphatab/core";
import type { Bend, Box, CellBox, Geometry, Layout, LinesBox, Name, NoteBox, NoteView, View } from "./contract.ts";
import { isSingleNoteArticulation } from "./fretted-techniques.ts";
import type { Drawing, DrawnBar } from "./model.ts";
import { GHOST_HEAD_PADDING } from "./technique-heads.ts";
import { restInkKey } from "./voice-ink.ts";

interface ChordLimits {
  left: number;
  right: number;
  headsByHeight?: Map<number, { left: number; right: number }>;
}

/** A connection endpoint with its box, the other tones of its beat and its system. */
export interface ConnectionAnchor {
  readonly tone: NoteView;
  readonly box: NoteBox["box"];
  readonly chord: Readonly<ChordLimits>;
  readonly lines: LinesBox;
  readonly beatLeft: number;
  readonly voice: number;
  readonly bar: number;
  /** The first bar index, also used to identify the SVG piece of the system. */
  readonly system: number;
}

export interface BendAttack {
  readonly lines: LinesBox;
  readonly system: number;
  right: number;
  readonly tones: {
    readonly note: Name;
    readonly string: number;
    readonly voice: number;
    readonly box: Box;
    readonly bend: Bend;
  }[];
}

/** Translates the places that alphaTab reports into places of our notes, cells and lines. */
export function readGeometry(
  drawing: Drawing,
  lookup: rendering.BoundsLookup,
  settings: Settings,
  pieces: Layout["pieces"],
) {
  const notes: NoteBox[] = [];
  const cells: CellBox[] = [];
  const lines: LinesBox[] = [];
  const ties: ConnectionAnchor[] = [];
  const transitions: ConnectionAnchor[] = [];
  const bends: BendAttack[] = [];
  const staves = new Set<model.Bar>();
  const { scale } = settings.display;
  let painted: ReadonlyMap<number, PaintedBeat> | null = null;
  const reported = lookup.staffSystems.flatMap(({ bars }) => bars.flatMap(({ bars }) => bars));
  for (const bounds of reported) {
    const drawn = drawing.bars.get(bounds.bar);
    if (!drawn) continue;
    // A fretted bar comes twice, first as the staff and then as the tab.
    const view: View = staves.has(bounds.bar) ? "tab" : "staff";
    staves.add(bounds.bar);
    const line = linesOf(drawn, bounds, view, settings);
    lines.push(line);
    if (view === "staff") {
      const hasRest = drawn.bar.voices.some(({ cells }) => cells.some(({ kind }) => kind === "rest"));
      const hasTechnique = bounds.beats.some(({ beat }) =>
        beat.notes.some((note) => isSingleNoteArticulation(drawing.notes.get(note)?.view.articulation)),
      );
      if (hasRest || bounds.bar.isMultiVoice || hasTechnique) painted ??= readInk(pieces, settings);
      cells.push(...cellsOf(drawn, bounds, hasRest && painted ? restInkOf(drawn, painted) : undefined));
    }
    const bendAttacks = new Map<number, BendAttack>();
    const system = bounds.masterBarBounds.staffSystemBounds?.bars[0]?.index;
    if (system !== undefined) {
      for (const { beat, notes } of bounds.beats) {
        if (notes?.some(({ note }) => drawing.notes.get(note)?.view.bend)) {
          bendAttacks.set(beat.absoluteDisplayStart, { lines: line, system, right: -Infinity, tones: [] });
        }
      }
    }
    for (const beat of bounds.beats) {
      const first = notes.length;
      const attack = bendAttacks.get(beat.beat.absoluteDisplayStart);
      const voice = drawn.bar.voices[beat.beat.voice.index]?.voice;
      if (attack && beat.beat.dots > 0) {
        painted ??= readInk(pieces, settings);
        for (const dot of painted.get(beat.beat.id)?.dots ?? []) {
          attack.right = Math.max(attack.right, dot.x + dot.width);
        }
      }
      let chord: ChordLimits | undefined;
      const staffInk = view === "staff" ? painted?.get(beat.beat.id) : undefined;
      const shift = bounds.bar.isMultiVoice && staffInk ? shiftOf(beat, staffInk.heads) : 0;
      for (const { note, noteHeadBounds: box } of beat.notes ?? []) {
        const known = drawing.notes.get(note);
        if (!known) continue;
        // alphaTab centers the numbers of a chord, but reports them flush left.
        const head = staffInk?.ownedHeads.get(note.id);
        const left = known.view.articulation === "ghost" ? GHOST_HEAD_PADDING * scale : 0;
        const x = view === "tab" ? beat.onNotesX - box.w / 2 : head === undefined ? box.x + shift : head - left;
        // For a number that shares its string, it reports the whole row.
        const row = view === "tab" ? drawing.rows.placeOf(note) : null;
        const placed = {
          x: x + (row ? row.left * scale : 0),
          y: box.y,
          width: row ? row.width * scale : box.w,
          height: box.h,
        };
        const tone = known.view;
        notes.push({ note: tone.note, event: known.event, view, box: placed });
        if (attack) {
          attack.right = Math.max(attack.right, placed.x + placed.width);
          if (tone.bend && tone.stop && voice !== undefined) {
            attack.tones.push({ note: tone.note, string: tone.stop.string, voice, box: placed, bend: tone.bend });
          }
        }
        const tie = tone.tieFrom || tone.tieTo;
        const transition = tone.transitionFrom || tone.transitionTo;
        if (!(tie || transition) || !tone.written || note.isPercussion || tone.articulation === "dead") continue;
        if (system === undefined || voice === undefined) continue;
        chord ??= { left: Infinity, right: -Infinity };
        const anchor: ConnectionAnchor = {
          tone,
          box: placed,
          chord,
          lines: line,
          beatLeft: beat.visualBounds.x,
          voice,
          bar: bounds.masterBarBounds.index,
          system,
        };
        if (tie) ties.push(anchor);
        if (transition) transitions.push(anchor);
      }
      if (chord) {
        // A connection leaves the chord horizontally clear of its other heads or fret digits.
        if (view === "staff" && notes.length - first > 1) chord.headsByHeight = new Map();
        for (let index = first; index < notes.length; index++) {
          const box = notes[index]?.box;
          if (!box) continue;
          chord.left = Math.min(chord.left, box.x);
          chord.right = Math.max(chord.right, box.x + box.width);
          if (chord.headsByHeight) {
            const y = box.y + box.height / 2;
            const row = chord.headsByHeight.get(y);
            if (row) {
              row.left = Math.min(row.left, box.x);
              row.right = Math.max(row.right, box.x);
            } else {
              chord.headsByHeight.set(y, { left: box.x, right: box.x });
            }
          }
        }
      }
    }
    bends.push(...bendAttacks.values());
  }
  const geometry: Geometry = { notes, cells, lines };
  return { geometry, ties, transitions, bends };
}

export function centerOf({ y, height }: Box): number {
  return y + height / 2;
}

/** Displaced unison heads use opposite sides, even if only one of them has a connection. */
export function unisonSideOf({ chord, box }: ConnectionAnchor): -1 | 1 | undefined {
  const row = chord.headsByHeight?.get(centerOf(box));
  if (!row || row.left === row.right) return;
  return box.x - row.left < row.right - box.x ? -1 : 1;
}

/** alphaTab reports the lower edge of the top line. The lines repeat at a fixed distance. */
function linesOf(drawn: DrawnBar, bounds: rendering.BarBounds, view: View, settings: Settings): LinesBox {
  const { oneStaffSpace, tabLineSpacing, staffLineThickness } = settings.display.resources.engravingSettings;
  const { scale } = settings.display;
  const { x, y, w } = bounds.realBounds;
  const top = y - (staffLineThickness / 2) * scale;
  const gap = (view === "staff" ? oneStaffSpace : tabLineSpacing) * scale;
  const count = view === "staff" ? bounds.bar.staff.standardNotationLineCount : bounds.bar.staff.tuning.length;
  const ledger = view === "staff" ? drawn.ledger : null;
  return {
    staff: drawn.staff.staff,
    measure: drawn.bar.measure,
    view,
    left: x,
    right: x + w,
    top,
    gap,
    count,
    ...(ledger?.above ? { highestLedger: top - ledger.above * gap } : {}),
    ...(ledger?.below ? { lowestLedger: top + (count - 1 + ledger.below) * gap } : {}),
  };
}

type RestInk = NonNullable<CellBox["restInk"]>;

function cellsOf(
  drawn: DrawnBar,
  bounds: rendering.BarBounds,
  rests: ReadonlyMap<model.Beat, RestInk> | undefined,
): CellBox[] {
  const places = new Map(bounds.beats.map(({ beat, onNotesX }) => [beat, onNotesX]));
  const placeOf = (beat: model.Beat): number => {
    const x = places.get(beat);
    if (x === undefined) throw new Error("alphaTab reported no place for a beat.");
    return x;
  };
  return drawn.bar.voices.flatMap(({ voice, cells }, voiceIndex) => {
    const beats = drawn.beats[voiceIndex] ?? [];
    const starts = beats.map(placeOf);
    return cells.flatMap((cell, index) => {
      const x = starts[index];
      const beat = beats[index];
      if (x === undefined || !beat) return [];
      const restInk = rests?.get(beat);
      return [
        {
          staff: drawn.staff.staff,
          voice,
          measure: drawn.bar.measure,
          index,
          onset: cell.onset,
          event: cell.kind === "space" ? null : cell.event,
          x,
          end: starts[index + 1] ?? bounds.realBounds.x + bounds.realBounds.w,
          ...(restInk && { restInk }),
        },
      ];
    });
  });
}

/**
 * Returns how far the heads of a beat moved to make way for another voice.
 *
 * alphaTab moves colliding heads apart while it paints, but it reports them as
 * if they had stayed. Only the drawing shows where they are.
 */
function shiftOf({ notes }: rendering.BeatBounds, painted: readonly number[]): number {
  if (!notes || painted.length === 0) return 0;
  return Math.min(...painted) - Math.min(...notes.map(({ noteHeadBounds }) => noteHeadBounds.x));
}

interface PaintedBeat {
  readonly heads: number[];
  readonly ownedHeads: Map<number, number>;
  readonly bodies: Box[];
  readonly dots: Box[];
}

const AUGMENTATION_DOT = 0xe1e7;
const REST_WHOLE = 0xe4e3;
const REST_128TH = 0xe4ea;

/** Reads the visible signs inside each alphaTab beat group. */
function readInk(pieces: Layout["pieces"], { display }: Settings): Map<number, PaintedBeat> {
  const {
    scale,
    resources: {
      engravingSettings: { glyphTop, glyphWidths, glyphHeights },
    },
  } = display;
  const beats = new Map<number, PaintedBeat>();
  for (const { box, svg } of pieces) {
    const groups: { id: number; depth: number }[] = [];
    let owned: { id: number; depth: number } | undefined;
    let depth = 0;
    for (const [markup, beatId, noteId, x, y, symbol] of svg.matchAll(PAINTED)) {
      if (markup === "</g>") {
        if (groups.at(-1)?.depth === depth) groups.pop();
        if (owned?.depth === depth) owned = undefined;
        depth -= 1;
        continue;
      }
      if (!markup.endsWith("/>")) depth += 1;
      if (beatId !== undefined) {
        groups.push({ id: Number(beatId), depth });
        continue;
      }
      if (noteId !== undefined) {
        owned = { id: Number(noteId), depth };
        continue;
      }
      const beat = groups.at(-1);
      const code = Number(symbol);
      const head = code >= 0xe0a0 && code <= 0xe0ff;
      const body = code >= REST_WHOLE && code <= REST_128TH;
      const dot = code === AUGMENTATION_DOT;
      if (!beat || !(head || body || dot)) continue;
      const ink: PaintedBeat = beats.get(beat.id) ?? { heads: [], ownedHeads: new Map(), bodies: [], dots: [] };
      beats.set(beat.id, ink);
      if (head) {
        const left = box.x + Number(x);
        if (!owned || !ink.ownedHeads.has(owned.id)) ink.heads.push(left);
        if (owned && !ink.ownedHeads.has(owned.id)) ink.ownedHeads.set(owned.id, left);
      } else {
        const top = glyphTop.get(code);
        const width = glyphWidths.get(code);
        const height = glyphHeights.get(code);
        if (
          top === undefined ||
          width === undefined ||
          height === undefined ||
          width <= 0 ||
          height <= 0 ||
          ![top, width, height, Number(x), Number(y)].every(Number.isFinite)
        )
          throw new Error("alphaTab reported invalid rest glyph geometry.");
        (body ? ink.bodies : ink.dots).push({
          x: box.x + Number(x),
          y: box.y + Number(y) - top * scale,
          width: width * scale,
          height: height * scale,
        });
      }
    }
  }
  return beats;
}

/** Beat groups, translated Bravura signs, and the intervening SVG group boundaries. */
const PAINTED =
  /<g class="b(\d+)">|<g class="tl-head-(\d+)">|<g transform="translate\((\S+) (\S+)\)" class="at" ><text[^>]*>&#(\d+);|<g\b[^>]*>|<\/g>/g;

function restInkOf(drawn: DrawnBar, painted: ReadonlyMap<number, PaintedBeat>): ReadonlyMap<model.Beat, RestInk> {
  const rests = new Map<model.Beat, RestInk>();
  const visible = new Map<string, RestInk | null>();
  const suppressed: { beat: model.Beat; key: string }[] = [];
  for (const [voiceIndex, voice] of drawn.bar.voices.entries()) {
    for (const [index, cell] of voice.cells.entries()) {
      if (cell.kind !== "rest") continue;
      const beat = drawn.beats[voiceIndex]?.[index];
      if (!beat) continue;
      const key = restInkKey(cell.onset, beat);
      const ink = painted.get(beat.id);
      if (!ink?.bodies.length) {
        suppressed.push({ beat, key });
        continue;
      }
      const marks: RestInk = [...ink.bodies, ...ink.dots].map((box) => ({ view: "staff", box }));
      rests.set(beat, marks);
      visible.set(key, visible.has(key) || ink.bodies.length !== 1 ? null : marks);
    }
  }
  // alphaTab coalesces equal renderer durations at one time. Share only one unambiguous printed body.
  for (const { beat, key } of suppressed) {
    const marks = visible.get(key);
    if (marks) rests.set(beat, marks);
  }
  return rests;
}
