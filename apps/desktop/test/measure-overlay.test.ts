import type { Geometry, MeasureHead, ScoreWindow } from "@too-loud/notation-adapter";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { MeasureSelection, measureBoxes } from "../src/workspace/MeasureSelection.tsx";

const heads = [
  { measure: "blue", number: 16, meter: null },
  { measure: "green", number: 17, meter: null },
  { measure: "red", number: 18, meter: null },
] as const satisfies readonly MeasureHead[];
const score: ScoreWindow = { session: "session", revision: "1", measureCount: 20, measures: heads, parts: [] };
const drawing = (scale: number, paired: "staff" | "tab"): Geometry => ({
  notes: [],
  cells: [],
  lines: heads.flatMap(({ measure }, index) => {
    const row = index === 2 ? 200 : 0;
    const [left, right] = index === 1 ? [180, 400] : [30, 180];
    const common = { measure, left: left * scale, right: right * scale, gap: 8 * scale };
    return [
      { ...common, staff: "upper", view: "staff", top: (row + 40) * scale, count: 5 },
      {
        ...common,
        staff: paired === "tab" ? "upper" : "lower",
        view: paired,
        top: (row + 100) * scale,
        count: paired === "tab" ? 6 : 5,
      },
    ];
  }),
});

test.each([
  [1, "tab"],
  [2, "tab"],
  [1, "staff"],
  [2, "staff"],
] as const)("whole measure marks span both lines at scale %s in %s, across rows and gaps", (scale, view) => {
  const geometry = drawing(scale, view);
  const range = { anchor: heads[2], focus: heads[0] };
  const height = view === "tab" ? 108 : 100;
  const expected = [
    [30, 36, 150, height],
    [180, 36, 220, height],
    [30, 236, 150, height],
  ];
  const marks = measureBoxes(score, geometry, range);
  expect(marks.map(({ number }) => number)).toEqual([16, 17, 18]);
  expect(marks.map(({ box: { x, y, width, height } }) => [x, y, width, height])).toEqual(
    expected.map((coordinates) => coordinates.map((coordinate) => coordinate * scale)),
  );
  const markup = renderToStaticMarkup(createElement(MeasureSelection, { score, geometry, range }));
  expect(markup.match(/class="measure-selection"/g)).toHaveLength(3);
  expect(markup).toContain(`data-bar="18" style="left:${30 * scale}px;top:${236 * scale}px`);
  expect(markup).not.toContain('class="selection"');
});

test("draws only projected bars and refuses a mismatched endpoint", () => {
  const geometry = drawing(1, "tab");
  const outside = { number: 15, measure: "gold" };
  expect(measureBoxes(score, geometry, { anchor: outside, focus: heads[1] }).map(({ number }) => number)).toEqual([
    16, 17,
  ]);
  expect(measureBoxes(score, geometry, { anchor: { ...outside, number: 16 }, focus: heads[1] })).toEqual([]);
});
