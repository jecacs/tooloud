import { expect, test } from "vitest";
import { createAlphaTabRenderer, validScoreFrettedTechniques } from "../src/index.ts";
import { signsOf } from "./drawing.ts";
import { guitar, note, rest, scoreWindow, space, value } from "./scores.ts";

const quarter = value("quarter");
const high = note("high", "E5", { string: 1, fret: 0 });
const mid = note("mid", "B4", { string: 2, fret: 0 });
const low = note("low", "G4", { string: 3, fret: 0 });
const chord = {
  kind: "notes",
  event: "chord",
  onset: "0",
  value: quarter,
  notes: [high, mid],
} as const;
const up = { ...chord, pickStroke: "up" } as const;
const down = { ...chord, event: "next", onset: "1", notes: [low], pickStroke: "down" } as const;

test("draws one pick direction per attack in linked staff and TAB, including a chord", async () => {
  const renderer = createAlphaTabRenderer();
  try {
    const layout = await renderer.layout({
      score: guitar([up, down, { ...chord, event: "plain", onset: "2", notes: [{ ...high, note: "plain" }] }]),
      width: 540,
      scale: 1,
    });
    const marks = signsOf(layout).filter(({ code }) => code === 0xe612 || code === 0xe610);
    expect(marks.sort((a, b) => a.x - b.x).map(({ code }) => code)).toEqual([0xe612, 0xe610]);
  } finally {
    renderer.dispose();
  }
});

test("accepts pick directions only on nonempty fretted notes cells", () => {
  for (const cell of [up, down, { ...up, tremoloBarVibrato: "wide" as const }, chord]) {
    expect(validScoreFrettedTechniques(guitar([cell]))).toBe(true);
  }
  for (const bad of [null, undefined, "Up", "none", 1, ["up"]]) {
    const cell = { ...chord };
    Object.assign(cell, { pickStroke: bad });
    expect(validScoreFrettedTechniques(guitar([cell]))).toBe(false);
  }
  for (const cell of [
    { ...rest("rest", "0", quarter), pickStroke: "up" },
    { ...space("0", quarter), pickStroke: "down" },
    { ...up, notes: [] },
    { ...chord, notes: [{ ...high, pickStroke: "up" }] },
    { ...chord, notes: [{ ...high, pickStroke: null }] },
  ] as const) {
    expect(validScoreFrettedTechniques(guitar([cell]))).toBe(false);
  }
  expect(
    validScoreFrettedTechniques(
      scoreWindow({ kind: "pitched" }, [{ name: "piano", clef: "treble", key: 0, bars: [[[up]]] }]),
    ),
  ).toBe(false);
});
