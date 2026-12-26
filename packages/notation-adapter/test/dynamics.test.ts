import { Settings } from "@coderline/alphatab/core";
import { expect, test } from "vitest";
import { createAlphaTabRenderer, type Layout, noteAt, type ScoreWindow } from "../src/index.ts";
import { buildDrawing } from "../src/model.ts";
import { linesOf, middleOf, signsOf } from "./drawing.ts";
import { blank, guitar, note, notes, rest, scoreWindow, space, value } from "./scores.ts";

// Expected SMuFL code points in the rendered SVG.
const signs = [
  ["ppp", 0xe52a],
  ["pp", 0xe52b],
  ["p", 0xe520],
  ["mp", 0xe52c],
  ["mf", 0xe52d],
  ["f", 0xe522],
  ["ff", 0xe52f],
  ["fff", 0xe530],
] as const;

const quarter = value("quarter");
const upper = note("upper", "E5", { string: 1, fret: 0 });
const lower = note("lower", "B4", { string: 2, fret: 0 });
const next = note("next", "F5", { string: 1, fret: 1 });
const last = note("last", "G5", { string: 1, fret: 3 });

function writeMarks(
  score: ScoreWindow,
  staffName: string,
  measure: string,
  ...dynamics: readonly {
    readonly onset: string;
    readonly voice: number | null;
    readonly level: (typeof signs)[number][0];
  }[]
): ScoreWindow {
  return {
    ...score,
    parts: score.parts.map((part) => ({
      ...part,
      staves: part.staves.map((staff) =>
        staff.staff === staffName
          ? { ...staff, bars: staff.bars.map((bar) => (bar.measure === measure ? { ...bar, dynamics } : bar)) }
          : staff,
      ),
    })),
  };
}

function dynamicSigns(layout: Layout) {
  return signsOf(layout).filter(({ code }) => code >= 0xe520 && code <= 0xe539);
}

async function render(score: ScoreWindow): Promise<Layout> {
  const renderer = createAlphaTabRenderer();
  try {
    return await renderer.layout({ score, width: 980, scale: 1 });
  } finally {
    renderer.dispose();
  }
}

test.each(signs)("draws the written %s under its exact attack", async (level, code) => {
  const triplet = value("eighth", 0, { actual: 3, normal: 2 });
  const score = guitar([
    space("0", triplet),
    notes("attack", "1/3", triplet, upper),
    notes("answer", "2/3", triplet, next),
    space("1", quarter),
    space("2", value("half")),
  ]);
  const layout = await render(
    writeMarks(
      score,
      "guitar",
      "m1",
      { onset: "1/3", voice: null, level },
      { onset: "1667/5000", voice: null, level: "fff" },
    ),
  );
  const marks = dynamicSigns(layout);
  expect(marks.map((mark) => mark.code)).toEqual([code]);
  const [mark] = marks;
  if (!mark) throw new Error("Missing dynamic glyph.");
  const { top, count, gap } = linesOf(layout, "m1", "staff");
  expect(mark.y).toBeGreaterThan(top + (count - 1) * gap);
  expect(mark.y).toBeLessThan(linesOf(layout, "m1", "tab").top);
  expect(mark.x).toBeCloseTo(middleOf(layout, "upper", "staff").x);
});

test("repeats an explicit mf, prints a chord once, and skips rests and spaces", async () => {
  const score = writeMarks(
    guitar(blank(), [
      notes("chord", "0", quarter, upper, lower),
      notes("repeat", "1", quarter, next),
      notes("plain", "2", quarter, last),
      rest("rest", "3", quarter),
    ]),
    "guitar",
    "m2",
    { onset: "0", voice: null, level: "mf" },
    { onset: "1", voice: null, level: "mf" },
    { onset: "3", voice: null, level: "f" },
  );
  const marked = writeMarks(score, "guitar", "m1", { onset: "0", voice: null, level: "p" });
  const renderer = createAlphaTabRenderer();
  try {
    const request = { score: marked, width: 980, scale: 1 };
    const layout = await renderer.layout(request);
    expect(dynamicSigns(layout).map(({ code }) => code)).toEqual([0xe52d, 0xe52d]);
    expect(await renderer.layout(request)).toEqual(layout);
    for (const [name, event] of [
      ["upper", "chord"],
      ["lower", "chord"],
      ["next", "repeat"],
      ["last", "plain"],
    ] as const) {
      for (const view of ["staff", "tab"] as const) {
        const { x, y } = middleOf(layout, name, view);
        expect(noteAt(layout.geometry, x, y)).toMatchObject({ note: name, event, view });
      }
    }
  } finally {
    renderer.dispose();
  }
});

test("the first unmarked attack in a later window has no dynamic glyph", async () => {
  const score = scoreWindow(
    { kind: "pitched" },
    [{ name: "staff", clef: "treble", key: 0, bars: [[[notes("e17", "0", value("whole"), note("n17", "C5"))]]] }],
    { first: 17, measureCount: 20 },
  );
  const layout = await render(score);
  expect(layout.geometry.notes.map(({ note }) => note)).toEqual(["n17"]);
  expect(dynamicSigns(layout)).toEqual([]);
});

test("voice marks take precedence and staff-wide marks are assigned once per staff", () => {
  const score = scoreWindow({ kind: "pitched" }, [
    {
      name: "upper staff",
      clef: "treble",
      key: 0,
      bars: [
        [
          [notes("a", "0", quarter, note("a", "C5")), notes("b", "1", quarter, note("b", "E5"))],
          [notes("c", "0", quarter, note("c", "G4")), notes("d", "1", quarter, note("d", "C4"))],
        ],
      ],
    },
    {
      name: "lower staff",
      clef: "bass",
      key: 0,
      bars: [[[notes("e", "0", quarter, note("e", "C3")), notes("f", "1", quarter, note("f", "E3"))]]],
    },
  ]);
  const upperStaff = writeMarks(
    score,
    "upper staff",
    "m1",
    { onset: "0", voice: null, level: "p" },
    { onset: "0", voice: 1, level: "f" },
    { onset: "1", voice: null, level: "mf" },
  );
  const both = writeMarks(upperStaff, "lower staff", "m1", { onset: "1", voice: 1, level: "pp" });
  const { bars } = buildDrawing(both, new Settings());
  expect(
    [...bars.values()].map(({ beats }) =>
      beats.map((voice) => voice.map((beat) => (beat.showDynamics ? beat.dynamics : null))),
    ),
  ).toEqual([
    [
      [5, 4],
      [2, null],
    ],
    [[null, 1]],
  ]);
});
