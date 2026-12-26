import type { model, rendering, Settings } from "@coderline/alphatab/core";
import type { CellBox, Geometry, Layout, LinesBox, NoteBox, NoteView, View } from "./contract.ts";
import type { Drawing, DrawnBar } from "./model.ts";

interface ChordLimits {
  left: number;
  right: number;
  headsByHeight?: Map<number, { left: number; right: number }>;
}

/** An existing tie end with its box, the other tones of its beat and its system. */
export interface TieAnchor {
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

/** Translates the places that alphaTab reports into places of our notes, cells and lines. */
export function readGeometry(
  drawing: Drawing,
  lookup: rendering.BoundsLookup,
  settings: Settings,
  pieces: Layout["pieces"],
): { geometry: Geometry; ties: readonly TieAnchor[] } {
  const notes: NoteBox[] = [];
  const cells: CellBox[] = [];
  const lines: LinesBox[] = [];
  const ties: TieAnchor[] = [];
  const staves = new Set<model.Bar>();
  const { scale } = settings.display;
  let painted: ReadonlyMap<number, readonly number[]> | null = null;
  const reported = lookup.staffSystems.flatMap(({ bars }) => bars.flatMap(({ bars }) => bars));
  for (const bounds of reported) {
    const drawn = drawing.bars.get(bounds.bar);
    if (!drawn) continue;
    // A fretted bar comes twice, first as the staff and then as the tab.
    const view: View = staves.has(bounds.bar) ? "tab" : "staff";
    staves.add(bounds.bar);
    const line = linesOf(drawn, bounds, view, settings);
    lines.push(line);
    if (view === "staff") cells.push(...cellsOf(drawn, bounds));
    for (const beat of bounds.beats) {
      const first = notes.length;
      let chord: ChordLimits | undefined;
      let shift = 0;
      if (view === "staff" && bounds.bar.isMultiVoice) {
        painted ??= readHeads(pieces);
        shift = shiftOf(beat, painted.get(beat.beat.id) ?? []);
      }
      for (const { note, noteHeadBounds: box } of beat.notes ?? []) {
        const known = drawing.notes.get(note);
        if (!known) continue;
        // alphaTab centers the numbers of a chord, but reports them flush left.
        const x = view === "tab" ? beat.onNotesX - box.w / 2 : box.x + shift;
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
        if (!(tone.tieFrom || tone.tieTo) || !tone.written || note.isPercussion || tone.articulation === "dead")
          continue;
        const master = bounds.masterBarBounds;
        const system = master.staffSystemBounds?.bars[0]?.index;
        const voice = drawn.bar.voices[beat.beat.voice.index]?.voice;
        if (system === undefined || voice === undefined) continue;
        chord ??= { left: Infinity, right: -Infinity };
        ties.push({
          tone,
          box: placed,
          chord,
          lines: line,
          beatLeft: beat.visualBounds.x,
          voice,
          bar: master.index,
          system,
        });
      }
      if (chord) {
        // A tie leaves the chord horizontally clear of its other heads or fret digits.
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
  }
  return { geometry: { notes, cells, lines }, ties };
}

/** alphaTab reports the lower edge of the top line. The lines repeat at a fixed distance. */
function linesOf(drawn: DrawnBar, bounds: rendering.BarBounds, view: View, settings: Settings): LinesBox {
  const { oneStaffSpace, tabLineSpacing, staffLineThickness } = settings.display.resources.engravingSettings;
  const { scale } = settings.display;
  const { x, y, w } = bounds.realBounds;
  const top = y - (staffLineThickness / 2) * scale;
  const gap = (view === "staff" ? oneStaffSpace : tabLineSpacing) * scale;
  const count = view === "staff" ? bounds.bar.staff.standardNotationLineCount : bounds.bar.staff.tuning.length;
  // E3 lies 3.5 spaces below the staff. Another quarter of a gap covers its lower half-space.
  const lowestLedger =
    view === "staff" && drawn.extraLedgerSpaces > 0
      ? { lowestLedger: top + (count - 1 + 3.75 + drawn.extraLedgerSpaces) * gap }
      : {};
  return {
    staff: drawn.staff.staff,
    measure: drawn.bar.measure,
    view,
    left: x,
    right: x + w,
    top,
    gap,
    count,
    ...lowestLedger,
  };
}

function cellsOf(drawn: DrawnBar, bounds: rendering.BarBounds): CellBox[] {
  const places = new Map(bounds.beats.map(({ beat, onNotesX }) => [beat, onNotesX]));
  const placeOf = (beat: model.Beat): number => {
    const x = places.get(beat);
    if (x === undefined) throw new Error("alphaTab reported no place for a beat.");
    return x;
  };
  return drawn.bar.voices.flatMap(({ voice, cells }, voiceIndex) => {
    const starts = (drawn.beats[voiceIndex] ?? []).map(placeOf);
    return cells.flatMap((cell, index) => {
      const x = starts[index];
      if (x === undefined) return [];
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

/** Reads the left edges of all noteheads from the drawing, by the number of their beat. */
function readHeads(pieces: Layout["pieces"]): Map<number, readonly number[]> {
  const beats = new Map<number, number[]>();
  for (const { box, svg } of pieces) {
    let heads: number[] = [];
    for (const [, beat, x, code] of svg.matchAll(PAINTED)) {
      if (beat) {
        heads = beats.get(Number(beat)) ?? [];
        beats.set(Number(beat), heads);
      } else if (isNotehead(Number(code))) {
        heads.push(Number(x) + box.x);
      }
    }
  }
  return beats;
}

/** The start of a beat or one sign of the music font. */
const PAINTED = /<g class="b(\d+)">|<g transform="translate\((\S+) \S+\)" class="at" ><text[^>]*>&#(\d+);/g;

/** SMuFL keeps one range for all noteheads. */
function isNotehead(code: number): boolean {
  return code >= 0xe0a0 && code <= 0xe0ff;
}
