import { Settings } from "@coderline/alphatab/core";
import { expect, test } from "vitest";
import { createAlphaTabRenderer, noteAt } from "../src/index.ts";
import { buildDrawing } from "../src/model.ts";
import { linesOf, middleOf, textsOf } from "./drawing.ts";
import { blank, guitar, note, notes, rest, space, value } from "./scores.ts";

const quarter = value("quarter");
const high = note("high", "E5", { string: 1, fret: 0 });
const low = note("low", "E3", { string: 6, fret: 0 });
const middle = note("middle", "B4", { string: 2, fret: 0 });
const answer = note("answer", "E5", { string: 2, fret: 5 });

function exercise(marked: boolean) {
  return guitar(
    [
      notes(
        "chord",
        "0",
        quarter,
        marked ? { ...high, letRing: true } : high,
        middle,
        marked ? { ...low, palmMute: true } : low,
      ),
      rest("rest", "1", quarter),
      space("2", quarter),
      space("3", quarter),
    ],
    ...Array.from({ length: 6 }, blank),
    [notes("end", "0", quarter, answer), space("1", quarter), space("2", quarter), space("3", quarter)],
  );
}

test("alphaTab receives each mark on its original tone and leaves the siblings plain", () => {
  const { notes } = buildDrawing(exercise(true), new Settings());
  expect(
    [...notes].map(([tone, { view, event }]) => [view.note, event, tone.isLetRing, tone.isPalmMute, tone.fret]),
  ).toEqual([
    ["high", "chord", true, false, 0],
    ["middle", "chord", false, false, 0],
    ["low", "chord", false, true, 0],
    ["answer", "end", false, false, 5],
  ]);
});

test.each([760, 420])("both effect labels appear only at the chord and preserve hit areas at %i px", async (width) => {
  const renderer = createAlphaTabRenderer();
  const drawing = await renderer.layout({ score: exercise(true), width, scale: 1.25 });
  const plain = await renderer.layout({ score: exercise(false), width, scale: 1.25 });
  renderer.dispose();

  const techniqueLabels = (drawing: typeof plain) =>
    textsOf(drawing).filter(({ text }) => /^(LetRing|P\.M\.)$/.test(text));
  const labels = techniqueLabels(drawing);
  expect(labels.map(({ text }) => text).sort()).toEqual(["LetRing", "P.M."]);
  expect(techniqueLabels(plain)).toEqual([]);
  const tab = linesOf(drawing, "m1", "tab");
  expect(
    new Set(drawing.geometry.lines.filter(({ view }) => view === "tab").map(({ top }) => top)).size,
  ).toBeGreaterThan(1);
  expect(drawing.width).toBeLessThanOrEqual(width);
  expect(new Set(labels.map(({ y }) => y)).size).toBe(2);
  for (const { x, y } of labels) {
    expect(x).toBeGreaterThan(tab.left);
    expect(x).toBeLessThan(tab.right);
    expect(y).toBeLessThan(tab.top);
  }
  for (const view of ["staff", "tab"] as const) {
    for (const [note, event] of [
      ["high", "chord"],
      ["middle", "chord"],
      ["low", "chord"],
      ["answer", "end"],
    ] as const) {
      const { x, y } = middleOf(drawing, note, view);
      expect(noteAt(drawing.geometry, x, y)).toMatchObject({ note, event, view });
    }
  }
});
