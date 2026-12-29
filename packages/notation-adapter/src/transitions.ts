import { isTransitionKind, type Layout, type Name, type TransitionKind, type View } from "./contract.ts";
import { type ConnectionAnchor, centerOf, unisonSideOf } from "./geometry.ts";
import { mutedInk, type VoiceInk } from "./voice-ink.ts";

type Piece = Layout["pieces"][number];
interface Point {
  readonly x: number;
  readonly y: number;
}

/** Draw within one written bar, using the individual note or fret boxes in each view. */
export function drawTransitions(
  anchors: readonly ConnectionAnchor[],
  systems: ReadonlyMap<number, number>,
  pieces: Piece[],
  ink?: VoiceInk,
): void {
  const byView: Record<View, Map<Name, ConnectionAnchor>> = { staff: new Map(), tab: new Map() };
  for (const anchor of anchors) byView[anchor.lines.view].set(anchor.tone.note, anchor);
  const marks = new Map<number, string[]>();
  for (const from of anchors) {
    const link = from.tone.transitionTo;
    if (!link || !isTransitionKind(link.kind)) continue;
    const { view, staff, gap } = from.lines;
    const to = byView[view].get(link.note);
    if (
      !to ||
      to.tone.transitionFrom?.note !== from.tone.note ||
      to.tone.transitionFrom.kind !== link.kind ||
      from.system !== to.system ||
      from.bar !== to.bar ||
      staff !== to.lines.staff ||
      from.voice !== to.voice ||
      !from.tone.stop ||
      !to.tone.stop ||
      from.tone.stop.string !== to.tone.stop.string ||
      from.tone.midi === null ||
      to.tone.midi === null ||
      from.tone.midi === to.tone.midi
    )
      continue;
    const index = systems.get(from.system);
    const piece = index === undefined ? undefined : pieces[index];
    if (index === undefined || !piece || to.chord.left <= from.chord.right) continue;
    const ascending = from.tone.midi < to.tone.midi;
    const inset = Math.min(gap * 0.18, (to.chord.left - from.chord.right) * 0.08);
    const start = tip(from, piece, inset, true, ascending);
    const end = tip(to, piece, inset, false, ascending);
    const color = mutedInk(ink, staff, from.voice)?.dim.rgba ?? "#000";
    const mark = drawing(link.kind, view, start, end, gap, color, ascending);
    const group = marks.get(index) ?? [];
    group.push(mark);
    marks.set(index, group);
  }
  for (const [index, group] of marks) {
    const piece = pieces[index];
    if (piece) pieces[index] = { ...piece, svg: piece.svg.replace(/<\/svg>$/, `${group.join("")}</svg>`) };
  }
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

function arrow(start: Point, end: Point, size: number): string {
  const distance = Math.hypot(end.x - start.x, end.y - start.y);
  const dx = (end.x - start.x) / distance;
  const dy = (end.y - start.y) / distance;
  const baseX = end.x - dx * size;
  const baseY = end.y - dy * size;
  return `M${baseX - dy * size * 0.48} ${baseY + dx * size * 0.48} L${end.x} ${end.y} L${baseX + dy * size * 0.48} ${baseY - dx * size * 0.48}`;
}

function drawing(
  kind: TransitionKind,
  view: View,
  start: Point,
  end: Point,
  gap: number,
  color: string,
  ascending: boolean,
): string {
  const width = end.x - start.x;
  const middle = { x: start.x + width / 2, y: (start.y + end.y) / 2 };
  const bend = Math.min(gap * (view === "staff" ? 1.7 : 1.05), width * 0.4);
  const upper = middle.y - bend;
  const slide = kind === "shiftSlide" || kind === "legatoSlide";
  const shaft = slide
    ? `M${start.x} ${start.y} L${end.x} ${end.y}`
    : `M${start.x} ${start.y} Q${middle.x} ${upper} ${end.x} ${end.y}`;
  const arrowhead = arrow(slide ? start : { x: middle.x, y: upper }, end, Math.min(gap * 0.43, width * 0.22));
  const slur =
    kind === "legatoSlide"
      ? ` M${start.x} ${start.y - gap * 0.17} Q${middle.x} ${upper} ${end.x} ${end.y - gap * 0.17}`
      : "";
  const letter = slide
    ? ""
    : `<text x="${middle.x}" y="${middle.y - bend / 2 - gap * 0.2}" fill="${color}" font-family="sans-serif" font-size="${gap * 0.91}" font-weight="600" text-anchor="middle">${kind === "hammerOn" ? "H" : "P"}</text>`;
  return `<g data-transition="${kind}" data-view="${view}" data-direction="${ascending ? "up" : "down"}" aria-hidden="true" pointer-events="none"><path d="${shaft} ${arrowhead}${slur}" fill="none" stroke="${color}" stroke-width="${gap * 0.12}" stroke-linecap="round" stroke-linejoin="round"/>${letter}</g>`;
}
