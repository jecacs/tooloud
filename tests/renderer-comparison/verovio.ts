/**
 * Draws with Verovio, the other candidate, behind the same interface.
 *
 * Verovio reads MEI text and engraves what the text says. So this file writes
 * the window as MEI and reads the places of the notes from the SVG. alphaTab
 * groups beams, chooses the visible accidentals and places the drums by itself.
 * Here the text has to say all of that.
 */

import type {
  BarView,
  Box,
  Cell,
  Clef,
  Exact,
  Geometry,
  Layout,
  LayoutRequest,
  NoteBase,
  NoteView,
  PartView,
  Renderer,
  ScoreWindow,
  StaffView,
  View,
  WrittenValue,
} from "@too-loud/notation-adapter";
import { VerovioToolkit } from "verovio/esm";
import createVerovioModule from "verovio/wasm";

/** The distance between two staff lines at scale 1, the same as alphaTab's. */
const GAP = 9;
/** The same distance in the units of Verovio's options and of its drawing. */
const PAGE_GAP = 18;
const DRAWN_GAP = 180;
const MARGIN = 40;
/** Half the width of a black notehead, by which empty time is centered. */
const HALF_HEAD = 113;

/** One line of music from the left to the right edge: a staff or a tab. */
interface Row {
  readonly staff: StaffView;
  readonly part: PartView;
  readonly view: View;
  readonly lines: number;
}

export async function createVerovioRenderer(): Promise<Renderer> {
  const toolkit = new VerovioToolkit(await createVerovioModule());
  let disposed = false;
  return {
    async layout(request) {
      if (disposed) throw new Error("The renderer is disposed.");
      return layOut(toolkit, request);
    },
    dispose() {
      if (!disposed) toolkit.destroy();
      disposed = true;
    },
  };
}

function layOut(toolkit: VerovioToolkit, { score, width, scale }: LayoutRequest): Layout {
  const rows = rowsOf(score);
  const pixels = (GAP * scale) / PAGE_GAP;
  toolkit.setOptions({
    // Every page holds one system, so each system becomes a piece of its own.
    systemMaxPerPage: 1,
    adjustPageHeight: true,
    pageHeight: 60_000,
    pageWidth: Math.round(width / pixels),
    pageMarginTop: MARGIN,
    pageMarginBottom: MARGIN,
    pageMarginLeft: MARGIN,
    pageMarginRight: MARGIN,
    header: "none",
    footer: "none",
    mnumInterval: 1,
    spacingStaff: 6,
    svgBoundingBoxes: true,
    svgHtml5: true,
    svgTextAsPaths: true,
    svgViewBox: true,
  });
  if (!toolkit.loadData(meiOf(score, rows))) throw new Error(`Verovio: ${toolkit.getLog()}`);

  const pieces: Layout["pieces"][number][] = [];
  const places = new Map<string, Box>();
  const lines = new Map<string, readonly Box[]>();
  let height = 0;
  for (let page = 1; page <= toolkit.getPageCount(); page++) {
    const svg = toolkit.renderToSVG(page);
    const size = /viewBox="0 0 (\d+) (\d+)"/.exec(svg);
    const box = { x: 0, y: height, width: Number(size?.[1]) * pixels, height: Number(size?.[2]) * pixels };
    readPlaces(svg, box.y, (GAP * scale) / DRAWN_GAP, places, lines);
    pieces.push({ box, svg: pieceOf(svg, box) });
    height += box.height;
  }
  return { width, height, pieces, geometry: geometryOf(rows, places, lines, scale) };
}

function rowsOf(score: ScoreWindow): Row[] {
  return score.parts.flatMap((part) =>
    part.staves.flatMap((staff): Row[] => {
      const row: Row = { part, staff, view: "staff", lines: 5 };
      if (part.instrument.kind !== "fretted") return [row];
      return [row, { part, staff, view: "tab", lines: part.instrument.strings.length }];
    }),
  );
}

// -------------------------------------------------------- the window as MEI

/** Names an element of the drawing by its place in the window. */
const idOf = (row: number, bar: number, ...rest: readonly number[]) => ["p", row, bar, ...rest].join("_");

function meiOf(score: ScoreWindow, rows: readonly Row[]): string {
  let definition = "";
  const measures = score.measures.map((head, bar) => {
    const staves = rows.map((row, index) => {
      const view = row.staff.bars[bar];
      return view ? staffOf(row, index, view, bar) : "";
    });
    // Clefs, keys and meters may change with any bar.
    const next = definitionOf(score, rows, bar);
    const changed = next === definition ? "" : next;
    definition = next;
    const end = head.number === score.measureCount ? ' right="end"' : "";
    return `${bar === 0 ? "" : changed}<measure n="${head.number}"${end}>${staves.join("")}</measure>`;
  });
  const music = `<score>${definitionOf(score, rows, 0)}<section>${measures.join("")}</section></score>`;
  const mei = '<mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.1"><meiHead/>';
  return `${mei}<music><body><mdiv>${music}</mdiv></body></music></mei>`;
}

function definitionOf(score: ScoreWindow, rows: readonly Row[], bar: number): string {
  const meter = score.measures[bar]?.meter;
  const groups = score.parts.map((part) => {
    const staves = rows.map((row, index) => {
      const view = row.staff.bars[bar];
      if (row.part !== part || !view) return "";
      if (row.view === "tab") {
        return `<staffDef n="${index + 1}" lines="${row.lines}" notationtype="tab.guitar"><clef shape="TAB" line="5"/></staffDef>`;
      }
      const time = meter ? ` meter.count="${meter.beats}" meter.unit="${meter.unit}"` : "";
      const key = part.instrument.kind === "percussion" ? "" : ` keysig="${keyOf(view.writtenKey)}"`;
      return `<staffDef n="${index + 1}" lines="5"${key}${time}><clef ${CLEFS[view.clef]}/></staffDef>`;
    });
    const symbol = part.instrument.kind === "fretted" ? "bracket" : part.staves.length > 1 ? "brace" : "none";
    return `<staffGrp symbol="${symbol}" bar.thru="true">${staves.join("")}</staffGrp>`;
  });
  return `<scoreDef><staffGrp>${groups.join("")}</staffGrp></scoreDef>`;
}

const keyOf = (sharps: number) => (sharps === 0 ? "0" : `${Math.abs(sharps)}${sharps > 0 ? "s" : "f"}`);

function staffOf(row: Row, index: number, bar: BarView, barIndex: number): string {
  const signs = accidentalsOf(bar);
  const layers = bar.voices.map(({ voice, cells }, voiceIndex) => {
    const written = cells.map((cell, cellIndex) => {
      const id = idOf(index, barIndex, voiceIndex, cellIndex);
      return row.view === "tab" ? tabCell(cell, id) : staffCell(cell, id, bar, signs);
    });
    if (row.view === "staff") beam(cells, written);
    return `<layer n="${voice}">${written.join("")}</layer>`;
  });
  return `<staff xml:id="${idOf(index, barIndex)}" n="${index + 1}">${layers.join("")}</staff>`;
}

const lengthOf = ({ base, dots }: WrittenValue) => `dur="${DURATIONS[base]}"${dots ? ` dots="${dots}"` : ""}`;

function staffCell(cell: Cell, id: string, bar: BarView, signs: ReadonlyMap<NoteView, string>): string {
  const value = lengthOf(cell.value);
  if (cell.kind !== "notes") return `<${cell.kind} xml:id="${id}" ${value}/>`;
  const notes = cell.notes.map((note, index) => {
    const own = `xml:id="${id}_${index}"`;
    if (!note.written) {
      const drum = DRUMS[note.midi ?? -1] ?? { place: 4 };
      return `<note ${own} loc="${drum.place}"${drum.cross ? ' head.shape="x"' : ""}/>`;
    }
    // Under an octave clef Verovio wants the pitch that sounds there.
    const octave = note.written.octave - (bar.clef.endsWith("OctaveDown") ? 1 : 0);
    const sign = signs.get(note);
    return `<note ${own} pname="${note.written.step.toLowerCase()}" oct="${octave}"${sign ? ` accid="${sign}"` : ""}/>`;
  });
  return `<chord xml:id="${id}" ${value}>${notes.join("")}</chord>`;
}

function tabCell(cell: Cell, id: string): string {
  const value = lengthOf(cell.value);
  if (cell.kind !== "notes") return `<space ${value}/>`;
  const notes = cell.notes.map(({ stop }, index) => {
    return stop ? `<note xml:id="${id}_${index}" tab.course="${stop.string}" tab.fret="${stop.fret}"/>` : "";
  });
  return `<tabGrp ${value}>${notes.join("")}</tabGrp>`;
}

/** Joins the short notes of each quarter under one beam. */
function beam(cells: readonly Cell[], written: string[]): void {
  const beatOf = (cell: Cell | undefined) => {
    const short = cell?.kind === "notes" && !["whole", "half", "quarter"].includes(cell.value.base);
    return short ? Math.floor(quarters(cell.onset)) : null;
  };
  const beats = cells.map(beatOf);
  for (const [index, beat] of beats.entries()) {
    if (beat === null) continue;
    const opens = beats[index - 1] !== beat;
    const closes = beats[index + 1] !== beat;
    if (opens && closes) continue;
    if (opens) written[index] = `<beam>${written[index]}`;
    if (closes) written[index] += "</beam>";
  }
}

/**
 * Finds the accidentals to show: a note needs one when it differs from the key,
 * or from the note before it on the same line in this bar.
 */
function accidentalsOf({ ladder, voices }: BarView): Map<NoteView, string> {
  const key = new Map(ladder.map(({ pitch }) => [pitch.step, pitch.alteration]));
  const lines = new Map<string, number>();
  const signs = new Map<NoteView, string>();
  const cells = voices.flatMap((voice) => voice.cells).filter((cell) => cell.kind === "notes");
  cells.sort((one, other) => quarters(one.onset) - quarters(other.onset));
  for (const note of cells.flatMap((cell) => cell.notes)) {
    if (!note.written) continue;
    const { step, octave, alteration } = note.written;
    const line = `${step}${octave}`;
    const before = lines.get(line) ?? key.get(step) ?? 0;
    if (before !== alteration) signs.set(note, ACCIDENTALS[alteration] ?? "n");
    lines.set(line, alteration);
  }
  return signs;
}

/** Only the order of notes and the beams use this number. */
function quarters(exact: Exact): number {
  const [over, under] = exact.split("/");
  return Number(over) / Number(under ?? 1);
}

const DURATIONS: Readonly<Record<NoteBase, number>> = {
  whole: 1,
  half: 2,
  quarter: 4,
  eighth: 8,
  sixteenth: 16,
  thirtySecond: 32,
  sixtyFourth: 64,
  hundredTwentyEighth: 128,
};

const ACCIDENTALS: Readonly<Record<number, string>> = { [-2]: "ff", [-1]: "f", 0: "n", 1: "s", 2: "x" };

const CLEFS: Readonly<Record<Clef, string>> = {
  treble: 'shape="G" line="2"',
  bass: 'shape="F" line="4"',
  alto: 'shape="C" line="3"',
  tenor: 'shape="C" line="4"',
  trebleOctaveDown: 'shape="G" line="2" dis="8" dis.place="below"',
  bassOctaveDown: 'shape="F" line="4" dis="8" dis.place="below"',
  percussion: 'shape="perc" line="3"',
};

/** The place on the staff and the head of a drum, by its MIDI number. Only the drums of the example. */
const DRUMS: Readonly<Record<number, { readonly place: number; readonly cross?: boolean }>> = {
  36: { place: 1 },
  38: { place: 5 },
  42: { place: 9, cross: true },
};

// ------------------------------------------------------ the SVG as geometry

/** Collects the bounding boxes and the lines of one system, in pixels of the whole drawing. */
function readPlaces(
  svg: string,
  top: number,
  pixels: number,
  places: Map<string, Box>,
  lines: Map<string, readonly Box[]>,
): void {
  const margin = /class="page-margin" transform="translate\((\d+), (\d+)\)"/.exec(svg);
  const place = (x: number, y: number, width: number, height: number): Box => ({
    x: (x + Number(margin?.[1])) * pixels,
    y: (y + Number(margin?.[2])) * pixels + top,
    width: width * pixels,
    height: height * pixels,
  });
  const boxes = /data-id="bbox-(p[_\d]+)"[^>]*>\s*<rect x="(-?\d+)" y="(-?\d+)" height="(\d+)" width="(\d+)"/g;
  for (const [, id = "", x, y, height, width] of svg.matchAll(boxes)) {
    places.set(id, place(Number(x), Number(y), Number(width), Number(height)));
  }
  const staves = /data-id="(p[_\d]+)" data-class="staff"[^>]*>\s*<g[^>]*>.*?<\/g>((?:\s*<path d="M[^"]*"[^>]*>)+)/gs;
  for (const [, id = "", paths = ""] of svg.matchAll(staves)) {
    const strokes = [...paths.matchAll(/M(-?\d+) (-?\d+) L(-?\d+) \2/g)].map(([, from, y, to]) =>
      place(Number(from), Number(y), Number(to) - Number(from), 0),
    );
    lines.set(id, strokes);
  }
}

function geometryOf(
  rows: readonly Row[],
  places: ReadonlyMap<string, Box>,
  lines: ReadonlyMap<string, readonly Box[]>,
  scale: number,
): Geometry {
  const geometry = { notes: [], cells: [], lines: [] } as { [K in keyof Geometry]: Geometry[K][number][] };
  const middleOf = (id: string) => {
    const box = places.get(id);
    return box ? box.x + box.width / 2 : Number.NaN;
  };
  for (const [index, row] of rows.entries()) {
    // A head may step aside for its neighbour, but a fret number stays on the column.
    const anchor = rows[index + 1]?.view === "tab" ? index + 1 : index;
    for (const [bar, view] of row.staff.bars.entries()) {
      const { staff } = row.staff;
      const { measure } = view;
      // A tab line has a gap at each number, so it comes in several strokes.
      const strokes = lines.get(idOf(index, bar)) ?? [];
      const heights = [...new Set(strokes.map((stroke) => stroke.y))];
      const left = Math.min(...strokes.map((stroke) => stroke.x));
      const right = Math.max(...strokes.map((stroke) => stroke.x + stroke.width));
      const top = heights[0] ?? Number.NaN;
      const gap = (heights[1] ?? Number.NaN) - top;
      geometry.lines.push({ staff, measure, view: row.view, left, right, top, gap, count: row.lines });

      for (const [voiceIndex, { voice, cells }] of view.voices.entries()) {
        const columns = cells.map((cell, cellIndex) => {
          const id = idOf(index, bar, voiceIndex, cellIndex);
          if (cell.kind === "rest") return middleOf(id);
          if (cell.kind === "space") return middleOf(id) + (HALF_HEAD * GAP * scale) / DRAWN_GAP;
          for (const [noteIndex, { note }] of cell.notes.entries()) {
            const box = places.get(`${id}_${noteIndex}`);
            if (box) geometry.notes.push({ note, event: cell.event, view: row.view, box });
          }
          return middleOf(`${idOf(anchor, bar, voiceIndex, cellIndex)}_0`);
        });
        if (row.view === "tab") continue;
        for (const [cellIndex, cell] of cells.entries()) {
          geometry.cells.push({
            staff,
            voice,
            measure,
            index: cellIndex,
            onset: cell.onset,
            event: cell.kind === "space" ? null : cell.event,
            x: columns[cellIndex] ?? Number.NaN,
            end: columns[cellIndex + 1] ?? right,
          });
        }
      }
    }
  }
  return geometry;
}

/** Gives a system its size on the page and takes the bounding boxes out again. */
function pieceOf(svg: string, { width, height }: Box): string {
  // The group of a bounding box is either closed at once or holds nothing but a rectangle.
  const boxes = /<g data-id="bbox-[^>]*(?:(?<=\/)>|(?<!\/)>.*?<\/g>)\s*/gs;
  return svg.replaceAll(boxes, "").replace("<svg ", `<svg width="${width}" height="${height}" style="display:block" `);
}
