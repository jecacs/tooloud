import { type ConnectionInk, includeCurve, inkOfPiece, type Point } from "./connection-ink.ts";
import type { Box, Layout, Name, ScoreWindow, TransitionKind, View } from "./contract.ts";
import { type ConnectionAnchor, centerOf, unisonSideOf } from "./geometry.ts";
import { validScoreTransitions } from "./transition-projection.ts";
import { mutedInk, type VoiceInk } from "./voice-ink.ts";

type Piece = Layout["pieces"][number];
type Continuation = "incoming" | "outgoing";
/** Use real note and fret boxes for every visible endpoint. */
export function drawTransitions(
  anchors: readonly ConnectionAnchor[],
  score: ScoreWindow,
  systems: ReadonlyMap<number, number>,
  pieces: Piece[],
  ink?: VoiceInk,
  occupied?: ConnectionInk,
): void {
  if (!validScoreTransitions(score)) return;
  const byView: Record<View, Map<Name, ConnectionAnchor>> = { staff: new Map(), tab: new Map() };
  for (const anchor of anchors) byView[anchor.lines.view].set(anchor.tone.note, anchor);
  const marks = new Map<number, string[]>();
  const add = (
    anchor: ConnectionAnchor,
    kind: TransitionKind,
    ascending: boolean,
    points: (piece: Piece) => readonly [Point, Point],
    continuation?: Continuation,
  ) => {
    const index = systems.get(anchor.system);
    const piece = index === undefined ? undefined : pieces[index];
    if (index === undefined || !piece) return;
    const [start, end] = points(piece);
    if (!(end.x > start.x)) return;
    const { view, staff, gap } = anchor.lines;
    const color = mutedInk(ink, staff, anchor.voice)?.dim.rgba ?? "#000";
    const group = marks.get(index) ?? [];
    const boxes = occupied && inkOfPiece(occupied, index);
    group.push(drawing(kind, view, start, end, gap, color, ascending, continuation, boxes));
    marks.set(index, group);
  };
  const continueAt = (anchor: ConnectionAnchor, kind: TransitionKind, ascending: boolean, side: Continuation) => {
    add(anchor, kind, ascending, (piece) => continuationPoints(anchor, piece, ascending, side), side);
  };

  for (const from of anchors) {
    const { transitionTo: link, transitionFrom: incoming, midi } = from.tone;
    if (incoming?.ascending !== undefined) continueAt(from, incoming.kind, incoming.ascending, "incoming");
    if (!link) continue;
    if (link.ascending !== undefined) {
      continueAt(from, link.kind, link.ascending, "outgoing");
      continue;
    }
    const { view, staff, gap } = from.lines;
    const to = byView[view].get(link.note);
    if (!to || to.lines.staff !== staff || to.voice !== from.voice || midi === null || to.tone.midi === null) continue;
    const ascending = midi < to.tone.midi;
    if (from.system === to.system) {
      const room = to.chord.left - from.chord.right;
      if (room <= 0) continue;
      const inset = Math.min(gap * 0.18, room * 0.08);
      add(from, link.kind, ascending, (piece) => [
        tip(from, piece, inset, true, ascending),
        tip(to, piece, inset, false, ascending),
      ]);
    } else {
      continueAt(from, link.kind, ascending, "outgoing");
      continueAt(to, link.kind, ascending, "incoming");
    }
  }
  for (const [index, group] of marks) {
    const piece = pieces[index];
    if (piece) pieces[index] = { ...piece, svg: piece.svg.replace(/<\/svg>$/, `${group.join("")}</svg>`) };
  }
}

function continuationPoints(anchor: ConnectionAnchor, piece: Piece, ascending: boolean, side: Continuation) {
  const { chord, lines, beatLeft } = anchor;
  const source = side === "outgoing";
  const boundary = source
    ? Math.min(lines.right, chord.right + 2.4 * lines.gap)
    : Math.max(lines.left, beatLeft - 0.5 * lines.gap, chord.left - 2.4 * lines.gap);
  const room = source ? boundary - chord.right : chord.left - boundary;
  const own = tip(anchor, piece, Math.min(lines.gap * 0.18, Math.max(0, room) * 0.08), source, ascending);
  const x = boundary - piece.box.x;
  const rise = Math.min(lines.gap * 0.7, Math.abs(x - own.x) * 0.5);
  const edge = { x, y: own.y + (source === ascending ? -rise : rise) };
  return source ? ([own, edge] as const) : ([edge, own] as const);
}

function tip(anchor: ConnectionAnchor, piece: Piece, inset: number, source: boolean, ascending: boolean): Point {
  const { box, chord, lines } = anchor;
  const displaced = unisonSideOf(anchor);
  if (displaced !== undefined) {
    return {
      x: box.x + box.width / 2 - piece.box.x,
      y: centerOf(box) + displaced * (box.height / 2 + inset) - piece.box.y,
    };
  }
  const direction = source === ascending ? 1 : -1;
  return {
    x: (source ? chord.right + inset : chord.left - inset) - piece.box.x,
    y: centerOf(box) + (lines.view === "tab" ? direction * lines.gap * 0.27 : 0) - piece.box.y,
  };
}

function arrow(start: Point, end: Point, size: number): readonly [Point, Point] {
  const distance = Math.hypot(end.x - start.x, end.y - start.y);
  const dx = (end.x - start.x) / distance;
  const dy = (end.y - start.y) / distance;
  const baseX = end.x - dx * size;
  const baseY = end.y - dy * size;
  return [
    { x: baseX - dy * size * 0.48, y: baseY + dx * size * 0.48 },
    { x: baseX + dy * size * 0.48, y: baseY - dx * size * 0.48 },
  ];
}

function drawing(
  kind: TransitionKind,
  view: View,
  start: Point,
  end: Point,
  gap: number,
  color: string,
  ascending: boolean,
  continuation?: Continuation,
  occupied?: Box[],
): string {
  const width = end.x - start.x;
  const middle = { x: start.x + width / 2, y: (start.y + end.y) / 2 };
  const bend = Math.min(gap * (view === "staff" ? 1.7 : 1.05), width * 0.4);
  const control = { x: middle.x, y: middle.y - bend };
  const slide = kind === "shiftSlide" || kind === "legatoSlide";
  const shaft = slide
    ? `M${start.x} ${start.y} L${end.x} ${end.y}`
    : `M${start.x} ${start.y} Q${control.x} ${control.y} ${end.x} ${end.y}`;
  const stroke = gap * 0.12;
  if (occupied) includeCurve(occupied, slide ? [start, end] : [start, control, end], stroke / 2);
  let arrowhead = "";
  if (continuation !== "outgoing") {
    const [left, right] = arrow(slide ? start : control, end, Math.min(gap * 0.43, width * 0.22));
    arrowhead = `M${left.x} ${left.y} L${end.x} ${end.y} L${right.x} ${right.y}`;
    if (occupied) {
      includeCurve(occupied, [left, end], stroke / 2, 0);
      includeCurve(occupied, [end, right], stroke / 2, 0);
    }
  }
  let slur = "";
  if (kind === "legatoSlide") {
    const from = { x: start.x, y: start.y - gap * 0.17 };
    const to = { x: end.x, y: end.y - gap * 0.17 };
    slur = ` M${from.x} ${from.y} Q${control.x} ${control.y} ${to.x} ${to.y}`;
    if (occupied) includeCurve(occupied, [from, control, to], stroke / 2);
  }
  const letterY = middle.y - bend / 2 - gap * 0.2;
  const fontSize = gap * 0.91;
  if (occupied && !slide) {
    occupied.push({ x: middle.x - fontSize / 2, y: letterY - fontSize, width: fontSize, height: 1.25 * fontSize });
  }
  const letter = slide
    ? ""
    : `<text x="${middle.x}" y="${letterY}" fill="${color}" font-family="sans-serif" font-size="${fontSize}" font-weight="600" text-anchor="middle">${kind === "hammerOn" ? "H" : "P"}</text>`;
  const side = continuation ? ` data-continuation="${continuation}"` : "";
  return `<g data-transition="${kind}" data-view="${view}" data-direction="${ascending ? "up" : "down"}"${side} aria-hidden="true" pointer-events="none"><path d="${shaft} ${arrowhead}${slur}" fill="none" stroke="${color}" stroke-width="${stroke}" stroke-linecap="round" stroke-linejoin="round"/>${letter}</g>`;
}
