import type { Box, CellBox, LinesBox, Shown } from "@too-loud/notation-adapter";
import { useLayoutEffect, useMemo, useSyncExternalStore } from "react";
import type { PreviewAnchor } from "../playback/player.ts";
import { playingBar } from "../workspace/overview.ts";
import type { Editor } from "./editor.ts";
import "./playhead.css";

interface PlayingMeasure {
  readonly box: Box;
  readonly cells: readonly CellBox[];
}

interface PaintedAnchor {
  readonly frame: number;
  readonly x: number;
}

const bottomOf = ({ top, count, gap }: LinesBox) => top + (count - 0.5) * gap;

/** Resolves only the active staff and voice, on the currently installed drawing. */
export function playingMeasure(
  { score, layout: { geometry } }: Shown,
  number: number | null,
  staff: string,
  voice: number,
): PlayingMeasure | null {
  const measure = score.measures.find((head) => head.number === number)?.measure;
  if (!measure) return null;
  const lines = geometry.lines.filter((line) => line.staff === staff && line.measure === measure);
  const own = lines.find(({ view }) => view === "staff");
  if (!own || !validLines(own)) return null;
  const tab = lines.length === 2 ? lines.find(({ view }) => view === "tab") : undefined;
  const cells = geometry.cells.filter(
    (cell) => cell.staff === staff && cell.measure === measure && cell.voice === voice,
  );
  const linked = tab && validLines(tab) ? linkedBox(own, tab, cells) : null;
  const top = own.top - own.gap / 2;
  const box = linked ?? { x: own.left, y: top, width: own.right - own.left, height: bottomOf(own) - top };
  const projected = score.parts
    .flatMap(({ staves }) => staves)
    .find((candidate) => candidate.staff === staff)
    ?.bars.find((bar) => bar.measure === measure)
    ?.voices.find((candidate) => candidate.voice === voice)?.cells;
  const aligned =
    linked &&
    projected?.length === cells.length &&
    cells.every(
      (cell, index) =>
        cell.index === index &&
        cell.onset === projected[index]?.onset &&
        Number.isFinite(cell.x) &&
        cell.x >= own.left &&
        cell.end > cell.x &&
        cell.end === (cells[index + 1]?.x ?? own.right),
    );
  return { box, cells: aligned ? cells : [] };
}

function linkedBox(staff: LinesBox, tab: LinesBox, cells: readonly CellBox[]): Box | null {
  const x = Math.max(staff.left, tab.left);
  const right = Math.min(staff.right, tab.right);
  // Both views can report the same edge with slightly different rounding, in CSS pixels.
  const rounding = 1e-6;
  if (
    right <= x ||
    !cells.length ||
    cells.some(({ x: start, end }) => start < x - rounding || end > right + rounding)
  ) {
    return null;
  }
  const y = Math.min(staff.top - staff.gap / 2, tab.top - tab.gap / 2);
  return { x, y, width: right - x, height: Math.max(bottomOf(staff), bottomOf(tab)) - y };
}

function validLines(line: LinesBox): boolean {
  const { left, right, top, count, gap } = line;
  return (
    [left, right, top, gap, bottomOf(line)].every(Number.isFinite) &&
    right > left &&
    Number.isSafeInteger(count) &&
    count > 0 &&
    gap > 0
  );
}

/** Give each tempo cut a place between the actual bounding cell columns. */
export function paintedAnchors(cells: readonly CellBox[], anchors: readonly PreviewAnchor[]): PaintedAnchor[] {
  const points: PaintedAnchor[] = [];
  let from = 0;
  for (const [index, cell] of cells.entries()) {
    const start = anchors[from];
    if (!start || start[0] !== cell.onset) return [];
    const next = cells[index + 1];
    let to = from + 1;
    while (next && to < anchors.length - 1 && anchors[to]?.[0] !== next.onset) to += 1;
    if (!next) to = anchors.length - 1;
    const end = anchors[to];
    if (!end || (next && to === anchors.length - 1)) return [];
    for (const [offset, frame, fraction] of anchors.slice(from, to)) {
      const x =
        offset === cell.onset ? cell.x : cell.x + ((fraction - start[2]) / (end[2] - start[2])) * (cell.end - cell.x);
      points.push({ frame, x });
    }
    if (!next) points.push({ frame: end[1], x: cell.end });
    from = to;
  }
  return points;
}

/** Interpolate visually using adjacent output-frame anchors and a half-open end. */
export function playheadX(points: readonly PaintedAnchor[], frame: number): number | undefined {
  const first = points[0];
  const last = points.at(-1);
  if (!first || !last || frame < first.frame || frame >= last.frame) return undefined;
  let low = 0;
  let high = points.length - 1;
  while (low + 1 < high) {
    const middle = (low + high) >>> 1;
    if ((points[middle]?.frame ?? last.frame) <= frame) low = middle;
    else high = middle;
  }
  const start = points[low];
  const end = points[high];
  if (!start || !end) return undefined;
  return start.x + ((frame - start.frame) / (end.frame - start.frame)) * (end.x - start.x);
}

export interface FollowInk {
  readonly bar: Box;
  readonly system: Box;
  readonly x: number | undefined;
}

function followInk(shown: Shown, number: number | null, staff: string, bar: Box): Omit<FollowInk, "x"> {
  const measure = shown.score.measures.find((head) => head.number === number)?.measure;
  const lines = shown.layout.geometry.lines;
  const own = lines.find((line) => line.staff === staff && line.measure === measure && line.view === "staff");
  if (!own) return { bar, system: bar };
  const tab = lines.find((line) => line.staff === staff && line.measure === measure && line.view === "tab");
  const y = tab && validLines(tab) ? Math.min(bar.y, tab.top - tab.gap / 2) : bar.y;
  const bottom = tab && validLines(tab) ? Math.max(bar.y + bar.height, bottomOf(tab)) : bar.y + bar.height;
  const span = { ...bar, y, height: bottom - y };
  const sameRow = lines.filter(
    (line) => line.staff === staff && line.view === "staff" && line.top === own.top && validLines(line),
  );
  const x = Math.min(bar.x, ...sameRow.map(({ left }) => left));
  const right = Math.max(bar.x + bar.width, ...sameRow.map(({ right }) => right));
  return { bar: span, system: { ...span, x, width: right - x } };
}

interface Props {
  readonly editor: Editor;
  readonly shown: Shown;
  readonly staff: string;
  readonly voice: number;
  readonly isCurrent: () => boolean;
  readonly onReveal?: (ink: FollowInk) => void;
}

export function Playhead({ editor, shown, staff, voice, isCurrent, onReveal }: Props) {
  const playback = useSyncExternalStore(editor.subscribePlayback, editor.playback);
  const number = playingBar(playback);
  const bar = useMemo(() => playingMeasure(shown, number, staff, voice), [shown, number, staff, voice]);
  const anchors = playback.cursor?.anchors;
  const points = useMemo(() => (bar && anchors ? paintedAnchors(bar.cells, anchors) : []), [bar, anchors]);
  const ink = useMemo(() => bar && followInk(shown, number, staff, bar.box), [bar, shown, number, staff]);
  const x = playback.cursor ? playheadX(points, playback.cursor.frame) : undefined;
  useLayoutEffect(() => {
    if (ink && onReveal && isCurrent()) onReveal({ ...ink, x });
  }, [ink, x, isCurrent, onReveal]);
  if (!bar || !isCurrent()) return null;

  const { box } = bar;
  return (
    <>
      <div
        className="playing-measure"
        data-bar={number}
        style={{ left: box.x, top: box.y, width: box.width, height: box.height }}
      />
      {x !== undefined && <div className="score-playhead" style={{ left: x, top: box.y, height: box.height }} />}
    </>
  );
}
