import type { Box, Geometry, MeasureHead, ScoreWindow } from "@too-loud/notation-adapter";

type Point = Pick<MeasureHead, "measure" | "number">;
interface Range {
  readonly anchor: Point;
  readonly focus: Point;
}

export const boundsOf = ({ anchor, focus }: Range) => ({
  first: Math.min(anchor.number, focus.number),
  last: Math.max(anchor.number, focus.number),
});

export const containsBar = (range: Range, number: number) => {
  const { first, last } = boundsOf(range);
  return number >= first && number <= last;
};

/** Each painted measure supplies its own horizontal and vertical bounds. */
export function measureBoxes(score: ScoreWindow, { lines }: Geometry, range: Range) {
  const currentEndpoint = ({ measure, number }: Point) => {
    const visible = score.measures.find((head) => head.number === number);
    return visible ? visible.measure === measure : !score.measures.some((head) => head.measure === measure);
  };
  if (!currentEndpoint(range.anchor) || !currentEndpoint(range.focus)) return [];
  return score.measures
    .filter(({ number }) => containsBar(range, number))
    .flatMap(({ measure, number }) => {
      const inBar = lines.filter((line) => line.measure === measure);
      if (!inBar.length) return [];
      const x = Math.min(...inBar.map(({ left }) => left));
      const y = Math.min(...inBar.map(({ top, gap }) => top - gap / 2));
      const right = Math.max(...inBar.map(({ right }) => right));
      const bottom = Math.max(...inBar.map(({ top, count, gap }) => top + (count - 0.5) * gap));
      const box: Box = { x, y, width: right - x, height: bottom - y };
      return [{ measure, number, box }];
    });
}

export function MeasureSelection({
  score,
  geometry,
  range,
}: {
  readonly score: ScoreWindow;
  readonly geometry: Geometry;
  readonly range: Range;
}) {
  return measureBoxes(score, geometry, range).map(({ measure, number, box }) => (
    <div
      key={measure}
      className="measure-selection"
      data-bar={number}
      style={{
        left: box.x,
        top: box.y,
        width: box.width,
        height: box.height,
      }}
    />
  ));
}
