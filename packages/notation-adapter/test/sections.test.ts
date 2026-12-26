import { expect, test } from "vitest";
import { createAlphaTabRenderer, noteAt, type ScoreWindow } from "../src/index.ts";
import { creditsOf, linesOf, middleOf, textsOf } from "./drawing.ts";
import { blank, GUITAR, guitar, note, notes, scoreWindow, value } from "./scores.ts";

function mark(score: ScoreWindow, labels: readonly (string | undefined)[]): ScoreWindow {
  return {
    ...score,
    measures: score.measures.map((head, index) => {
      const section = labels[index];
      return section === undefined ? head : { ...head, section };
    }),
  };
}

test("draws a rehearsal mark above the start of an empty measure", async () => {
  const score = mark(
    guitar([notes("attack", "0", value("whole"), note("open", "E5", { string: 1, fret: 0 }))], blank()),
    [undefined, "Verse"],
  );
  const renderer = createAlphaTabRenderer();
  try {
    const layout = await renderer.layout({ score, width: 980, scale: 1 });
    expect(textsOf(layout).map(({ text }) => text)).toEqual(expect.arrayContaining(["1", "0"]));
    for (const view of ["staff", "tab"] as const) {
      const { x, y } = middleOf(layout, "open", view);
      expect(noteAt(layout.geometry, x, y)).toMatchObject({ note: "open", event: "attack", view });
    }

    const [label, ...others] = textsOf(layout).filter(({ text }) => text === "Verse");
    expect(label).toBeDefined();
    expect(others).toEqual([]);
    const { left, right, top } = linesOf(layout, "m2", "staff");
    expect(label?.x).toBeGreaterThanOrEqual(left);
    expect(label?.x).toBeLessThan(right);
    expect(label?.y).toBeLessThan(top);
  } finally {
    renderer.dispose();
  }
});

test.each([1, 1.25, 2])("prints literal sections alongside shared TAB labels at scale %s", async (scale) => {
  const opening = [
    notes(
      "shared string",
      "0",
      value("whole"),
      { ...note("dead", "E5", { string: 1, fret: 0 }), articulation: "dead" },
      note("octave", "E6", { string: 1, fret: 12 }),
    ),
  ];
  const score = mark(guitar(opening, blank(), blank()), ["x", "-1", `<tag>&"'`]);
  const renderer = createAlphaTabRenderer();
  try {
    const marked = await renderer.layout({ score, width: 900, scale });
    const text = textsOf(marked);
    expect(text.map(({ text }) => text)).toEqual(
      expect.arrayContaining(["x", "-1", "12", "&lt;tag&gt;&amp;&quot;&#39;"]),
    );
    expect(marked.pieces.some(({ svg }) => svg.includes("<tag>"))).toBe(false);
    const xs = text.filter(({ text }) => text === "x");
    expect(xs).toHaveLength(2);
    expect(xs[0]?.y).toBeLessThan(linesOf(marked, "m1", "staff").top);
    expect(xs[1]?.y).toBeGreaterThan(linesOf(marked, "m1", "tab").top - 13 * scale);
    for (const name of ["dead", "octave"]) {
      for (const view of ["staff", "tab"] as const) {
        const { x, y } = middleOf(marked, name, view);
        expect(noteAt(marked.geometry, x, y)).toMatchObject({ note: name, event: "shared string", view });
      }
    }
  } finally {
    renderer.dispose();
  }
});

test.each([1, 1.25, 2])("bounds adjacent long marks on a later window at scale %s", async (scale) => {
  const page = scoreWindow(GUITAR, [{ name: "guitar", clef: "trebleOctaveDown", key: 0, bars: [[], [blank()], []] }], {
    first: 254,
    measureCount: 256,
  });
  const labels = ["A".repeat(32), "B".repeat(32), "界".repeat(32)];
  const score = mark(page, labels);
  const renderer = createAlphaTabRenderer();
  try {
    const width = 522;
    const marked = await renderer.layout({ score, width, scale });
    expect(marked.width).toBeLessThanOrEqual(width + 0.1);
    expect(creditsOf(marked)).toHaveLength(1);
    for (const [index, prefix] of ["A", "B", "界"].entries()) {
      const [ink, ...others] = textsOf(marked).filter(({ text }) => text.startsWith(prefix));
      expect(ink).toBeDefined();
      expect(others).toEqual([]);
      expect(ink?.text.endsWith("…")).toBe(true);
      expect(ink?.text.length).toBeLessThan(labels[index]?.length ?? 0);
      const { left, right, top } = linesOf(marked, `m${254 + index}`, "staff");
      expect(ink?.x).toBeGreaterThanOrEqual(left);
      expect(ink?.x).toBeLessThan(right);
      expect(ink?.y).toBeLessThan(top);
    }
    expect(score.measures.map(({ section }) => section)).toEqual(labels);
  } finally {
    renderer.dispose();
  }
});
