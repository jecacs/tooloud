import { type ConnectionInk, includeCurve, inkOfPiece } from "./connection-ink.ts";
import type { Box, Layout, Name, ScoreWindow, View } from "./contract.ts";
import { type ConnectionAnchor, centerOf, unisonSideOf } from "./geometry.ts";
import type { Drawing } from "./model.ts";
import { mutedInk, type VoiceInk } from "./voice-ink.ts";

type Pieces = Layout["pieces"][number][];
type Side = -1 | 1;

/** Engrave the projected edges after layout. Both notes keep their own alphaTab glyphs. */
export function drawTies(
  anchors: readonly ConnectionAnchor[],
  score: ScoreWindow,
  drawing: Drawing,
  systems: ReadonlyMap<number, number>,
  pieces: Pieces,
  ink?: VoiceInk,
  occupied?: ConnectionInk,
): void {
  const visible = new Set<Name>();
  for (const { view } of drawing.notes.values()) visible.add(view.note);
  const placed: Record<View, Map<Name, ConnectionAnchor>> = { staff: new Map(), tab: new Map() };
  for (const anchor of anchors) placed[anchor.lines.view].set(anchor.tone.note, anchor);

  const first = score.measures[0];
  const last = score.measures.at(-1);
  const clippedAtStart = !!first && first.number > 1;
  const clippedAtEnd = !!last && last.number < score.measureCount;
  // In a nonlinear form a written interior bar can play next to a bar outside the window.
  const jumpsOutside = score.tieEditingUnavailable === true && (clippedAtStart || clippedAtEnd);
  const paths = new Map<number, string[]>();
  const add = (from: ConnectionAnchor | undefined, to: ConnectionAnchor | undefined, direction: Side) => {
    const anchor = from ?? to;
    if (!anchor) return;
    const index = systems.get(anchor.system);
    if (index === undefined) return;
    const piece = pieces[index];
    const fromTip = tipOf(from ?? anchor, 1, direction);
    const toTip = tipOf(to ?? anchor, -1, direction);
    const start = from ? fromTip.x : incomingStart(anchor);
    const end = to ? toTip.x : outgoingEnd(anchor);
    if (index === undefined || !piece || end <= start) return;
    const inset = Math.min(anchor.lines.gap * 0.1, (end - start) * 0.1);
    const path = arc(
      start + (from && !fromTip.centered ? inset : 0) - piece.box.x,
      fromTip.y - piece.box.y,
      end - (to && !toTip.centered ? inset : 0) - piece.box.x,
      toTip.y - piece.box.y,
      direction * anchor.lines.gap,
      occupied && inkOfPiece(occupied, index),
    );
    const group = paths.get(index) ?? [];
    const fill = mutedInk(ink, anchor.lines.staff, anchor.voice)?.dim.rgba ?? "#000";
    group.push(`<path data-tie="${anchor.lines.view}" d="${path}" fill="${fill}" pointer-events="none"/>`);
    paths.set(index, group);
  };

  for (const anchor of anchors) {
    const { tieTo, tieFrom, note } = anchor.tone;
    const { view, staff } = anchor.lines;
    if (tieTo) {
      const to = placed[view].get(tieTo);
      if (to && to.tone.tieFrom === note && staff === to.lines.staff && anchor.voice === to.voice) {
        const direction = sideOf(anchor, to);
        if (followsOnTheLine(anchor, to)) {
          add(anchor, to, direction);
        } else {
          add(anchor, undefined, unisonSideOf(anchor) ?? direction);
          add(undefined, to, unisonSideOf(to) ?? direction);
        }
      } else if (!visible.has(tieTo) && (jumpsOutside || (clippedAtEnd && anchor.bar === drawing.barCount - 1))) {
        add(anchor, undefined, sideOf(anchor));
      }
    }
    if (tieFrom && !visible.has(tieFrom) && (jumpsOutside || (clippedAtStart && anchor.bar === 0))) {
      add(undefined, anchor, sideOf(anchor));
    }
  }

  for (const [index, group] of paths) {
    const piece = pieces[index];
    if (piece) pieces[index] = { ...piece, svg: piece.svg.replace(/<\/svg>$/, `${group.join("")}</svg>`) };
  }
}

/** A direct arc follows written time within a system and cannot skip a written bar. */
function followsOnTheLine(from: ConnectionAnchor, to: ConnectionAnchor): boolean {
  return from.system === to.system && to.bar >= from.bar && to.bar <= from.bar + 1 && from.chord.right < to.chord.left;
}

/** Bend toward the outer side of the staff or TAB. */
function sideOf(from: ConnectionAnchor, to = from): Side {
  const unison = unisonSideOf(from) ?? unisonSideOf(to);
  if (unison !== undefined) return unison;
  const place = ({ box, lines }: ConnectionAnchor) => (centerOf(box) - lines.top) / lines.gap - (lines.count - 1) / 2;
  return place(from) + place(to) < 0 ? -1 : 1;
}

/** A unison tip points to its own head, above or below the ink of both heads. */
function tipOf(anchor: ConnectionAnchor, horizontal: Side, vertical: Side) {
  const { box, lines, chord } = anchor;
  const y = centerOf(box);
  if (unisonSideOf(anchor) !== undefined) {
    return { x: box.x + box.width / 2, y: y + vertical * (box.height / 2 + lines.gap * 0.12), centered: true };
  }
  return { x: horizontal === 1 ? chord.right : chord.left, y: y + vertical * lines.gap * 0.28, centered: false };
}

/** Short continuations remain near their real note and inside their written bar. */
function outgoingEnd({ chord, lines }: ConnectionAnchor): number {
  return Math.min(lines.right, chord.right + 2.4 * lines.gap);
}

function incomingStart({ chord, lines, beatLeft }: ConnectionAnchor): number {
  // The beat begins after the system's clef and signatures. Keep just a little of its leading space.
  return Math.max(lines.left, beatLeft - 0.5 * lines.gap, chord.left - 2.4 * lines.gap);
}

/** Two cubic curves meet at their tips. The outer one gives the tie its tapered ink. */
function arc(x: number, y: number, endX: number, endY: number, gap: number, occupied?: Box[]): string {
  const width = endX - x;
  const left = x + width * 0.3;
  const right = endX - width * 0.3;
  const bend = Math.sign(gap) * Math.min(Math.abs(gap) * 0.64, width * 0.45);
  const outer = bend + Math.sign(gap) * Math.min(Math.abs(gap) * 0.23, width * 0.17);
  if (occupied) {
    const start = { x, y };
    const end = { x: endX, y: endY };
    const inner = [
      { x: left, y: y + bend },
      { x: right, y: endY + bend },
    ] as const;
    const enclosing = [
      { x: left, y: y + outer },
      { x: right, y: endY + outer },
    ] as const;
    // The tapered fill lies between the two cubics. Reserve the envelope of each segment.
    const inside: Box[] = [];
    const outside: Box[] = [];
    includeCurve(inside, [start, ...inner, end], 0);
    includeCurve(outside, [start, ...enclosing, end], 0);
    for (const [index, box] of inside.entries()) {
      const edge = outside[index] ?? box;
      const top = Math.min(box.y, edge.y);
      occupied.push({ ...box, y: top, height: Math.max(box.y + box.height, edge.y + edge.height) - top });
    }
  }
  return `M${x} ${y} C${left} ${y + bend} ${right} ${endY + bend} ${endX} ${endY} C${right} ${endY + outer} ${left} ${y + outer} ${x} ${y} Z`;
}
