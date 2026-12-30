import { expect, test } from "vitest";
import { createAlphaTabRenderer, type Layout, noteAt, validScoreFrettedTechniques } from "../src/index.ts";
import { middleOf, signsOf } from "./drawing.ts";
import { guitar, note, rest, scoreWindow, space, value } from "./scores.ts";

const quarter = value("quarter");
const high = note("high", "E5", { string: 1, fret: 0 });
const mid = note("mid", "B4", { string: 2, fret: 0 });
const chord = { kind: "notes", event: "chord", onset: "0", value: quarter, notes: [high, mid] } as const;
const literal = 'Café & "e\u0301"  go';

function beatLabels(layout: Layout) {
  return layout.pieces.flatMap(({ svg, box }) =>
    [...svg.matchAll(/<g class="tl-beat-text-\d+"[^>]*><text x="(\S+)" y="(\S+)"[^>]*>([^<]*)<\/text>/g)].map(
      ([, x, y, text]) => ({ x: box.x + Number(x), y: box.y + Number(y), text }),
    ),
  );
}

test("validates literal text on nonempty fretted attacks only", () => {
  for (const beatText of [literal, "grad", "🎵".repeat(32), "\ufeffvalue"]) {
    expect(validScoreFrettedTechniques(guitar([{ ...chord, beatText }]))).toBe(true);
  }
  for (const beatText of [
    null,
    undefined,
    [],
    42,
    "",
    "🎵".repeat(33),
    " leading",
    "trailing\u00a0",
    "a\tb",
    "a\n",
    "a\u0085b",
    "a\u2028b",
    "a\u2029b",
    "a\u202eb",
    "a\u2066b",
    "a\ud800b",
    "<b",
    "b>",
  ]) {
    const cell = { ...chord };
    Object.assign(cell, { beatText });
    expect(validScoreFrettedTechniques(guitar([cell]))).toBe(false);
  }
  for (const cell of [
    { ...rest("rest", "0", quarter), beatText: literal },
    { ...space("0", quarter), beatText: literal },
    { ...chord, beatText: literal, notes: [] },
    { ...chord, beatText: literal, notes: [high, { ...mid, stop: null }] },
    { ...chord, beatText: literal, notes: [{ ...high, stop: { string: 0, fret: 2 } }] },
    { ...chord, beatText: literal, event: "" },
    { ...chord, notes: [{ ...high, beatText: literal }] },
    { ...chord, notes: [{ ...high, beatText: undefined }] },
    Object.setPrototypeOf({ ...chord }, { beatText: literal }),
  ]) {
    expect(validScoreFrettedTechniques(guitar([cell]))).toBe(false);
  }
  const marked = { ...chord, beatText: literal };
  expect(
    validScoreFrettedTechniques(
      scoreWindow({ kind: "pitched" }, [{ name: "piano", clef: "treble", key: 0, bars: [[[marked]]] }]),
    ),
  ).toBe(false);
});

test("draws one escaped instruction per attack alongside other marks", async () => {
  const renderer = createAlphaTabRenderer();
  try {
    const layout = await renderer.layout({
      score: guitar([
        { ...chord, beatText: literal, pickStroke: "up", tremoloBarVibrato: "wide" },
        { ...chord, event: "gradual", onset: "1", notes: [{ ...high, note: "gradual" }], beatText: "grad" },
        { ...chord, event: "next", onset: "2", notes: [{ ...high, note: "next" }], beatText: literal },
        rest("rest", "3", quarter),
      ]),
      width: 540,
      scale: 1,
    });
    const labels = beatLabels(layout);
    expect(labels.map(({ text }) => text)).toEqual([
      "Café &amp; &quot;e\u0301&quot;  go",
      "grad",
      "Café &amp; &quot;e\u0301&quot;  go",
    ]);
    for (const [index, id] of ["high", "gradual", "next"].entries()) {
      const { x, y } = middleOf(layout, id, "staff");
      const label = labels[index];
      if (!label) throw new Error("Missing beat text.");
      expect(Math.abs(label.x - x)).toBeLessThan(12);
      expect(label.y).toBeLessThan(y);
    }
    expect(signsOf(layout).filter(({ code }) => code === 0xe612)).toHaveLength(1);
  } finally {
    renderer.dispose();
  }
});

test("fits long adjacent labels while keeping their linked note targets", async () => {
  const renderer = createAlphaTabRenderer();
  try {
    const long = "W".repeat(32);
    const score = guitar([
      { ...chord, beatText: long },
      { ...chord, event: "next", onset: "1", notes: [{ ...high, note: "next" }], beatText: long },
    ]);
    const layout = await renderer.layout({
      score: {
        ...score,
        measures: score.measures.map((measure) => ({ ...measure, section: "Verse" })),
      },
      width: 280,
      scale: 1.25,
    });
    const labels = beatLabels(layout);
    expect(labels).toHaveLength(2);
    expect(layout.pieces.some(({ svg }) => svg.includes(">Verse</text>"))).toBe(true);
    for (const [index, notes] of [["high", "mid"], ["next"]].entries()) {
      expect(labels[index]?.text).toMatch(/^W+…$/u);
      for (const id of notes) {
        for (const view of ["staff", "tab"] as const) {
          const { x, y } = middleOf(layout, id, view);
          expect(noteAt(layout.geometry, x, y)).toMatchObject({ note: id, view });
        }
      }
    }
  } finally {
    renderer.dispose();
  }
});
