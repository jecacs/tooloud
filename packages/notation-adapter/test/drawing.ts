import type { Box, Layout, LinesBox, View } from "../src/contract.ts";

/** Signs of the music font by their SMuFL names. */
export const SIGN = {
  bracketTop: 0xe003,
  bracketBottom: 0xe004,
  gClef: 0xe050,
  gClef8vb: 0xe052,
  fClef: 0xe062,
  percussionClef: 0xe069,
  tabClef: 0xe06d,
  four: 0xe084,
  headWhole: 0xe0a2,
  headHalf: 0xe0a3,
  headBlack: 0xe0a4,
  headX: 0xe0a9,
  flagUp: 0xe240,
  flagDown: 0xe241,
  flat: 0xe260,
  natural: 0xe261,
  sharp: 0xe262,
  doubleSharp: 0xe263,
  doubleFlat: 0xe264,
  dot: 0xe1e7,
  restQuarter: 0xe4e5,
  tupletThree: 0xe883,
} as const;

const ACCIDENTALS: readonly number[] = [SIGN.flat, SIGN.natural, SIGN.sharp, SIGN.doubleSharp, SIGN.doubleFlat];

export interface Sign {
  readonly code: number;
  readonly x: number;
  readonly y: number;
}

/**
 * Reads the music signs from the pictures alone, so that the tests compare the
 * reported geometry with what is drawn.
 */
export function signsOf(layout: Layout): Sign[] {
  const pattern = /<g transform="translate\((\S+) (\S+)\)" class="at" ><text[^>]*>&#(\d+);/g;
  return layout.pieces.flatMap(({ box, svg }) =>
    [...svg.matchAll(pattern)].map(([, x, y, code]) => ({
      code: Number(code),
      x: box.x + Number(x),
      y: box.y + Number(y),
    })),
  );
}

/** Reads the plain texts: fret numbers and bar numbers. */
export function textsOf(layout: Layout): { text: string; x: number; y: number }[] {
  const pattern = /<text x="(\S+)" y="(\S+)" style='[^']*'[^>]*>([^<]*)<\/text>/g;
  return layout.pieces.flatMap(({ box, svg }) =>
    [...svg.matchAll(pattern)].map(([, x, y, text]) => ({
      text: text ?? "",
      x: box.x + Number(x),
      y: box.y + Number(y),
    })),
  );
}

/** The pieces of the thin gray lines of all staves and tabs. A line leaves out what stands on it. */
export function linePiecesOf(layout: Layout): Pick<Box, "x" | "y" | "width">[] {
  const pattern = /<rect x="(\S+)" y="(\S+)" width="(\S+)" height="\S+" fill="#A5A5A5"/g;
  return layout.pieces.flatMap(({ box, svg }) =>
    [...svg.matchAll(pattern)].map(([, x, y, width]) => ({
      x: box.x + Number(x),
      y: box.y + Number(y),
      width: Number(width),
    })),
  );
}

/** Where alphaTab's credit stands. Its letters are the only curves in the outline of the staff lines. */
export function creditsOf(layout: Layout): Box[] {
  return layout.pieces.flatMap(({ box, svg }) =>
    [...svg.matchAll(/<path d="([^"]{5000,})" fill="#A5A5A5"/g)].map(([, outline = ""]) => {
      const numbers = [...outline.matchAll(/C([^A-Za-z]+)/g)].flatMap(([, points = ""]) =>
        points.trim().split(/[ ,]+/),
      );
      const along = (axis: number) => numbers.filter((_, index) => index % 2 === axis).map(Number);
      const [xs, ys] = [along(0), along(1)];
      const [x, y] = [Math.min(...xs), Math.min(...ys)];
      return { x: box.x + x, y: box.y + y, width: Math.max(...xs) - x, height: Math.max(...ys) - y };
    }),
  );
}

/** The bar lines that end a score are thicker than all others. Returns where they end. */
export function finalLinesOf(layout: Layout): number[] {
  const pattern = /<rect x="(\S+)" y="\S+" width="(\S+)" height="\S+" fill="#222211"/g;
  const lines = layout.pieces.flatMap(({ box, svg }) =>
    [...svg.matchAll(pattern)].map(([, x, width]) => ({ x: box.x + Number(x), width: Number(width) })),
  );
  // The bracket at the left edge is as thick.
  const left = Math.min(...layout.geometry.lines.map((lines) => lines.left));
  return lines.filter(({ x, width }) => width > 3 && x > left).map(({ x, width }) => x + width);
}

export function headsOf(layout: Layout): Sign[] {
  const heads: readonly number[] = [SIGN.headWhole, SIGN.headHalf, SIGN.headBlack, SIGN.headX];
  return signsOf(layout).filter(({ code }) => heads.includes(code));
}

/** The accidentals beside notes. Those of the key stand left of the first cell. */
export function accidentalsOf(layout: Layout): Sign[] {
  const first = Math.min(...layout.geometry.cells.map(({ x }) => x));
  const widest = 25;
  return signsOf(layout).filter(({ code, x }) => ACCIDENTALS.includes(code) && x > first - widest);
}

export function linesOf(layout: Layout, measure: string, view: View, staff = "guitar"): LinesBox {
  const lines = layout.geometry.lines.find(
    (lines) => lines.measure === measure && lines.view === view && lines.staff === staff,
  );
  if (!lines) throw new Error(`No ${view} in ${measure} of ${staff}.`);
  return lines;
}

/** The middle of a note, and nothing else about its box. */
export function middleOf(layout: Layout, note: string, view: View): { x: number; y: number } {
  const found = layout.geometry.notes.filter((box) => box.note === note && box.view === view);
  const [only] = found;
  if (!only || found.length !== 1) throw new Error(`${found.length} boxes of ${note} in the ${view}.`);
  return { x: only.box.x + only.box.width / 2, y: only.box.y + only.box.height / 2 };
}
