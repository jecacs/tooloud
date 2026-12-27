import type { CellBox, Geometry, LinesBox, Name, NoteBox, View } from "./contract.ts";

/** How far a click may lie above or below the lines and their ledger lines, in distances between two lines. */
const REACH = 5;

/**
 * Finds the staff or the tab under a point, or the nearest one within reach.
 *
 * A string owns half of the distance to the next one on both of its sides. A tab
 * has nothing above string 1, but the ledger lines of its staff come down there.
 * So that room belongs to the staff, as far as the staff reaches. Reserved
 * ledger positions also take precedence over a neighboring system's margin.
 */
export function linesAt(geometry: Geometry, x: number, y: number): LinesBox | null {
  const inReach = geometry.lines
    .filter(({ left, right }) => x >= left && x < right)
    .map((lines) => ({ lines, distance: distanceTo(geometry, lines, y) }))
    .filter(({ lines, distance }) => distance <= REACH * lines.gap || inLedger(lines, y))
    .sort((one, other) => one.distance - other.distance)
    .map(({ lines }) => lines);
  const own = inReach.find((lines) => stringAt(lines, y) !== null) ?? inReach.find((lines) => inLedger(lines, y));
  if (own) return own;
  const [nearest] = inReach;
  if (!nearest) return null;
  const { view, staff, measure, top } = nearest;
  if (view === "staff" || y >= top) return nearest;
  return (
    inReach.find((lines) => lines.view === "staff" && lines.staff === staff && lines.measure === measure) ?? nearest
  );
}

function inLedger({ top, count, gap, highestLedger = top, lowestLedger }: LinesBox, y: number): boolean {
  const bottom = top + (count - 1) * gap;
  return (y < top && y >= highestLedger) || (y > bottom && y <= (lowestLedger ?? bottom));
}

/**
 * How far a height lies above or below the lines of a system.
 *
 * Ledger lines can carry a note closer to other lines than to its own. The
 * renderer makes room for it in all bars of the system, so the staff reaches
 * as far as its highest and its lowest note there.
 */
function distanceTo({ lines, cells, notes }: Geometry, { staff, view, top, gap, count }: LinesBox, y: number): number {
  const isInSystem = (other: LinesBox) => other.staff === staff && other.view === view && other.top === top;
  const measures = new Set(lines.filter(isInSystem).map(({ measure }) => measure));
  const events = new Set(
    cells.filter((cell) => cell.staff === staff && measures.has(cell.measure)).map(({ event }) => event),
  );
  const boxes = notes.filter((note) => note.view === view && events.has(note.event)).map(({ box }) => box);
  const above = Math.min(top, ...boxes.map((box) => box.y));
  const below = Math.max(top + (count - 1) * gap, ...boxes.map((box) => box.y + box.height));
  return Math.max(above - y, y - below, 0);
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

/** Finds the explicit written rests whose painted bodies or dots contain the point. */
export function restsAt(geometry: Geometry, x: number, y: number): readonly { cell: CellBox; view: View }[] {
  const hits: { cell: CellBox; view: View }[] = [];
  for (const cell of geometry.cells) {
    for (const { view, box } of cell.restInk ?? []) {
      if (
        x >= box.x &&
        x <= box.x + box.width &&
        y >= box.y &&
        y <= box.y + box.height &&
        !hits.some((hit) => hit.cell === cell && hit.view === view)
      )
        hits.push({ cell, view });
    }
  }
  return hits;
}

/**
 * Numbers of one beat that share a string stand in a row. Between two of them
 * the nearer one is meant.
 *
 * Numbers can be taller than the distance between two strings, so those of two
 * strings reach the same heights. There only the nearer string counts.
 */
function numberBetween(geometry: Geometry, x: number, y: number): NoteBox | null {
  const under = linesAt(geometry, x, y);
  const tab = geometry.lines.find(
    ({ view, staff, measure }) => view === "tab" && staff === under?.staff && measure === under.measure,
  );
  if (!tab) return null;
  // Beyond the outer strings the outer one is still the nearest.
  const string = stringAt(tab, y) ?? (y < tab.top ? 1 : tab.count);
  const isInBar = ({ event }: NoteBox) =>
    geometry.cells.some((cell) => cell.event === event && cell.staff === tab.staff && cell.measure === tab.measure);
  const row = geometry.notes
    .filter(({ view, box }) => view === "tab" && y >= box.y && y <= box.y + box.height)
    .filter((note) => stringAt(tab, note.box.y + note.box.height / 2) === string && isInBar(note))
    .sort((one, other) => one.box.x - other.box.x);
  const next = row.findIndex(({ box }) => box.x > x);
  const [left, right] = [row[next - 1], row[next]];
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

/** The lines and the cells of one voice in one bar. */
function voiceOf({ lines, cells }: Geometry, { staff, voice, measure }: Pick<CellBox, "staff" | "voice" | "measure">) {
  return {
    lines: lines.find((lines) => lines.staff === staff && lines.measure === measure),
    cells: cells.filter((cell) => cell.staff === staff && cell.voice === voice && cell.measure === measure),
  };
}

/** A cell starts half a notehead before its center, or halfway from the cell before it when a bar is crowded. */
const startOf = (cell: CellBox, previous: CellBox, lines: LinesBox) =>
  cell.x - Math.min(lines.gap * 0.6, (cell.x - previous.x) / 2);

/**
 * Finds the cell of a voice at a horizontal position. The clef and other space
 * before the first cell belong to that cell.
 */
export function cellAt(geometry: Geometry, staff: Name, voice: number, measure: Name, x: number): CellBox | null {
  const { lines, cells } = voiceOf(geometry, { staff, voice, measure });
  if (!lines || x < lines.left || x >= lines.right) return null;
  return (
    cells.findLast((cell, index) => {
      const previous = cells[index - 1];
      return !previous || x >= startOf(cell, previous, lines);
    }) ?? null
  );
}

/**
 * How much room a cell has for places of its own, to the right of its center.
 *
 * The room ends where the next cell starts and before all signs of its notes,
 * because a click there means the next cell.
 */
export function roomOf(geometry: Geometry, cell: CellBox): number {
  const { lines, cells } = voiceOf(geometry, cell);
  const next = cells.find(({ index }) => index === cell.index + 1);
  if (!lines || !next) return cell.end - cell.x;
  const signs = geometry.notes.filter(({ event }) => event === next.event).map(({ box }) => box.x);
  return Math.max(0, Math.min(startOf(next, cell, lines), ...signs) - cell.x);
}
