import type { model, rendering, Settings } from "@coderline/alphatab/core";
import type { CellBox, Geometry, Layout, LinesBox, NoteBox, View } from "./contract.ts";
import type { Drawing, DrawnBar } from "./model.ts";

/** Translates the places that alphaTab reports into places of our notes, cells and lines. */
export function readGeometry(
  drawing: Drawing,
  lookup: rendering.BoundsLookup,
  settings: Settings,
  pieces: Layout["pieces"],
): Geometry {
  const notes: NoteBox[] = [];
  const cells: CellBox[] = [];
  const lines: LinesBox[] = [];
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
    lines.push(linesOf(drawn, bounds, view, settings));
    if (view === "staff") cells.push(...cellsOf(drawn, bounds));
    for (const beat of bounds.beats) {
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
        notes.push({
          note: known.view.note,
          event: known.event,
          view,
          box: {
            x: x + (row ? row.left * scale : 0),
            y: box.y,
            width: row ? row.width * scale : box.w,
            height: box.h,
          },
        });
      }
    }
  }
  return { notes, cells, lines };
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
