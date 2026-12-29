import type { Box } from "./contract.ts";

export interface Point {
  readonly x: number;
  readonly y: number;
}

/** Occupied ink by SVG piece, measured in that piece's coordinates. */
export type ConnectionInk = Map<number, Box[]>;

export function inkOfPiece(ink: ConnectionInk, index: number): Box[] {
  const found = ink.get(index);
  if (found) return found;
  const boxes: Box[] = [];
  ink.set(index, boxes);
  return boxes;
}

/** A Bézier stays inside its control points' bounds. Subdivide for local bounds along the link. */
export function includeCurve(boxes: Box[], curve: readonly Point[], padding: number, depth = 3): void {
  if (depth === 0) {
    const xs = curve.map(({ x }) => x);
    const ys = curve.map(({ y }) => y);
    const x = Math.min(...xs) - padding;
    const y = Math.min(...ys) - padding;
    boxes.push({ x, y, width: Math.max(...xs) + padding - x, height: Math.max(...ys) + padding - y });
    return;
  }
  const left: Point[] = [];
  const right: Point[] = [];
  let points = curve;
  while (points.length > 0) {
    const first = points[0];
    const last = points.at(-1);
    if (!first || !last) break;
    left.push(first);
    right.unshift(last);
    points = points.slice(1).map((next, index) => {
      const previous = points[index] ?? next;
      return { x: (previous.x + next.x) / 2, y: (previous.y + next.y) / 2 };
    });
  }
  includeCurve(boxes, left, padding, depth - 1);
  includeCurve(boxes, right, padding, depth - 1);
}
