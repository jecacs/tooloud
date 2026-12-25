import { Settings } from "@coderline/alphatab/core";
import { expect, test } from "vitest";
import { createAlphaTabRenderer, noteAt } from "../src/index.ts";
import { buildDrawing } from "../src/model.ts";
import { linesOf, middleOf, textsOf } from "./drawing.ts";
import { blank, guitar, note, notes, rest, space, value } from "./scores.ts";

const quarter = value("quarter");

function score(marked: boolean) {
  const high = note("high", "G5", { string: 1, fret: 3 });
  return guitar([
    notes(
      "chord",
      "0",
      quarter,
      marked ? { ...high, letRing: true } : high,
      note("low", "C#5", { string: 2, fret: 2 }),
    ),
    notes("answer", "1", quarter, note("third", "A4", { string: 3, fret: 2 })),
    space("2", quarter),
    space("3", quarter),
  ]);
}

test("alphaTab finishes a quarter-note chord with only its marked tone carrying Let ring", () => {
  const { notes } = buildDrawing(score(true), new Settings());
  expect([...notes].map(([tone, { view }]) => [view.note, tone.isLetRing, tone.beat.displayDuration])).toEqual([
    ["high", true, 960],
    ["low", false, 960],
    ["third", false, 960],
  ]);
});

test.each([760, 420])(
  "the renderer fits the effect and leaves both linked chord tones hittable at %i px",
  async (width) => {
    const renderer = createAlphaTabRenderer();
    const marked = await renderer.layout({ score: score(true), width, scale: 1.25 });
    const unmarked = await renderer.layout({ score: score(false), width, scale: 1.25 });
    renderer.dispose();

    const labels = textsOf(marked).filter(({ text }) => text === "LetRing");
    expect(labels).toHaveLength(1);
    expect(textsOf(unmarked).some(({ text }) => text === "LetRing")).toBe(false);
    const tab = linesOf(marked, "m1", "tab");
    expect(marked.width).toBeLessThanOrEqual(width);
    expect(labels[0]?.x).toBeGreaterThan(tab.left);
    expect(labels[0]?.x).toBeLessThan(tab.right);
    expect(labels[0]?.y).toBeLessThan(tab.top);

    for (const view of ["staff", "tab"] as const) {
      for (const name of ["high", "low"] as const) {
        const { x, y } = middleOf(marked, name, view);
        expect(noteAt(marked.geometry, x, y)).toMatchObject({ note: name, event: "chord", view });
      }
    }
    expect(marked.geometry.cells.map(({ onset }) => onset)).toEqual(["0", "1", "2", "3"]);
  },
);

test("a rest and empty bars end the displayed mark, even across a system break", async () => {
  const high = { ...note("high", "G5", { string: 1, fret: 3 }), letRing: true };
  const writing = guitar(
    [notes("first", "0", quarter, high), rest("rest", "1", quarter), space("2", quarter), space("3", quarter)],
    ...Array.from({ length: 7 }, blank),
  );
  const renderer = createAlphaTabRenderer();
  const drawing = await renderer.layout({ score: writing, width: 420, scale: 1.5 });
  renderer.dispose();

  const tabs = drawing.geometry.lines.filter(({ view }) => view === "tab");
  expect(new Set(tabs.map(({ top }) => top)).size).toBeGreaterThan(1);
  const mark = textsOf(drawing).filter(({ text }) => text === "LetRing");
  expect(mark).toHaveLength(1);
  expect(mark[0]?.y).toBeLessThan(linesOf(drawing, "m1", "tab").top);
});
