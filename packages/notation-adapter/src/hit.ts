import type { CellBox, Geometry, LinesBox, Name, NoteBox } from "./contract.ts";

/** How far a click may lie above or below the lines, in distances between two lines. */
const REACH = 5;

/** How far a height lies above or below the lines. */
const distanceTo = ({ top, gap, count }: LinesBox, y: number): number =>
  Math.max(top - y, y - top - (count - 1) * gap, 0);

/**
 * Finds the staff or the tab under a point, or the nearest one within reach.
 *
 * A tab has nothing above string 1, but the ledger lines of its staff come down
 * there. So that room belongs to the staff, as far as the staff reaches.
 */
export function linesAt(geometry: Geometry, x: number, y: number): LinesBox | null {
  const inReach = geometry.lines.filter(
    (lines) => x >= lines.left && x < lines.right && distanceTo(lines, y) <= REACH * lines.gap,
  );
  const [nearest] = inReach.sort((one, other) => distanceTo(one, y) - distanceTo(other, y));
  if (!nearest) return null;
  const { view, staff, measure, top } = nearest;
  if (view === "staff" || y >= top || stringAt(nearest, y) !== null) return nearest;
  return (
    inReach.find((lines) => lines.view === "staff" && lines.staff === staff && lines.measure === measure) ?? nearest
  );
}

/** Finds the note whose head or fret number is under a point. */
export function noteAt(geometry: Geometry, x: number, y: number): NoteBox | null {
  let nearest: NoteBox | null = null;
  let least = Number.POSITIVE_INFINITY;
  for (const note of geometry.notes) {
    const { box } = note;
    if (x < box.x || x > box.x + box.width || y < box.y || y > box.y + box.height) continue;
    // The heads of a chord overlap, so the nearest center wins.
    const distance = Math.hypot(x - box.x - box.width / 2, y - box.y - box.height / 2);
    if (distance < least) {
      nearest = note;
      least = distance;
    }
  }
  return nearest ?? numberBetween(geometry, x, y);
}

/** Numbers of one beat that share a string stand in a row. Between two of them the nearer one is meant. */
function numberBetween({ notes }: Geometry, x: number, y: number): NoteBox | null {
  const level = notes
    .filter(({ view, box }) => view === "tab" && y >= box.y && y <= box.y + box.height)
    .sort((one, other) => one.box.x - other.box.x);
  const next = level.findIndex(({ box }) => box.x > x);
  const [left, right] = [level[next - 1], level[next]];
  if (!left || !right || left.event !== right.event) return null;
  return x - left.box.x - left.box.width < right.box.x - x ? left : right;
}

/** Returns the string at a height of a tab. String 1 is the top line. */
export function stringAt(lines: LinesBox, y: number): number | null {
  if (lines.view !== "tab") return null;
  const string = Math.round((y - lines.top) / lines.gap) + 1;
  return string >= 1 && string <= lines.count ? string : null;
}

/** Returns the place at a height of a staff. Place 0 is the bottom line, 1 the space above it. */
export function placeAt(lines: LinesBox, y: number): number | null {
  if (lines.view !== "staff") return null;
  const bottom = lines.top + (lines.count - 1) * lines.gap;
  // Adding zero turns a negative zero into zero.
  return Math.round(((bottom - y) / lines.gap) * 2) + 0;
}

/**
 * Finds the cell of a voice at a horizontal position.
 *
 * A cell starts up to half a notehead before its center, with the midpoint
 * between centers as the limit when a bar is crowded. The clef and other space
 * before the first cell belong to that cell.
 */
export function cellAt(geometry: Geometry, staff: Name, voice: number, measure: Name, x: number): CellBox | null {
  const lines = geometry.lines.find((lines) => lines.staff === staff && lines.measure === measure);
  if (!lines || x < lines.left || x >= lines.right) return null;
  const cells = geometry.cells.filter(
    (cell) => cell.staff === staff && cell.voice === voice && cell.measure === measure,
  );
  const half = lines.gap * 0.6;
  return (
    cells.findLast((cell, index) => {
      const previous = cells[index - 1];
      return !previous || x >= cell.x - Math.min(half, (cell.x - previous.x) / 2);
    }) ?? null
  );
}
