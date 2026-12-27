import { Settings } from "@coderline/alphatab";
import { describe, expect, test } from "vitest";
import type { Layout, ScoreWindow } from "../src/contract.ts";
import { createAlphaTabRenderer, noteAt } from "../src/index.ts";
import { buildDrawing } from "../src/model.ts";
import { SIGN, signsOf } from "./drawing.ts";
import { note, notes, space, value } from "./scores.ts";
import {
  denseRhythm,
  dottedEighth,
  eighth,
  gappedRhythms,
  mixedRhythm,
  plainDotted128th,
  quarterLandmark,
  rhythmPair,
  short,
  singleDotted,
  sixteenth,
  thirtySecond,
  triplet,
} from "./short-rhythm.ts";

const plainDotted64th = { value: value("sixtyFourth", 2), units: 42 };
const tripletDotted64th = { value: value("sixtyFourth", 2, triplet), units: 28 };
const tripletSingleDotted = { value: value("hundredTwentyEighth", 1, triplet), units: 12 };
const literalSixFour = { value: value("hundredTwentyEighth", 2, { actual: 6, normal: 4 }), units: 14 };
const afterLongRun = [{ duration: eighth }, { duration: sixteenth }, { duration: short }];
const afterShortRun = [{ duration: dottedEighth }, { duration: thirtySecond }, { duration: short }];

const plain = rhythmPair("plain double-dotted 128ths", [
  { duration: plainDotted128th, count: 4, restAt: 2 },
  ...afterLongRun,
]);

const sixFour = rhythmPair("literal 6:4 double-dotted 128ths", [
  { duration: literalSixFour, count: 6, restAt: 1 },
  ...afterLongRun,
]);

const tone = (id: string, onset: string, duration = short.value) =>
  notes(id, onset, duration, note(`${id}-note`, "E5", { string: 1, fret: 0 }));
const fraction = (onset: string, actual: number, normal: number) =>
  space(onset, value("hundredTwentyEighth", 0, { actual, normal }));
const quarterWithEighth = rhythmPair("ordinary eighth and space", [
  { duration: eighth },
  { duration: eighth, empty: true },
]);
const integerGap = quarterLandmark("integer 15-tick spacer", [
  tone("ordinary-short", "0", plainDotted64th.value),
  space("7/64", eighth.value),
  space("39/64", sixteenth.value),
  space("55/64", thirtySecond.value),
  fraction("63/64", 2, 1),
]);
const tinyGap = quarterLandmark("tiny 0.96-tick spacer", [
  fraction("0", 125, 4),
  tone("after-tiny", "1/1000"),
  space("129/4000", eighth.value),
  space("2129/4000", sixteenth.value),
  space("3129/4000", thirtySecond.value),
  space("3629/4000", value("sixtyFourth")),
  fraction("3879/4000", 125, 121),
]);
const compensatedPrefix = [
  fraction("0", 60, 1),
  tone("after-half-tick", "1/1920"),
  fraction("61/1920", 15, 1),
  tone("after-two-ticks", "13/384"),
  space("25/384", eighth.value),
  space("217/384", sixteenth.value),
  space("313/384", thirtySecond.value),
  space("361/384", short.value),
  fraction("373/384", 12, 11),
];
const compensatedGap = quarterLandmark("compensated half-tick spacer", compensatedPrefix);
const fallbackGap = quarterLandmark("2.5-tick spacers before two unrepresentable gaps", [
  tone("before-first-spacer", "0", plainDotted128th.value),
  fraction("7/128", 12, 1),
  tone("before-second-spacer", "11/192", plainDotted128th.value),
  fraction("43/384", 12, 1),
  tone("before-third-spacer", "11/96"),
  fraction("7/48", 12, 1),
  tone("before-fourth-spacer", "19/128"),
  fraction("23/128", 12, 1),
  tone("before-fifth-spacer", "35/192"),
  fraction("41/192", 12, 1),
  tone("before-first-fallback", "83/384", singleDotted.value),
  space("101/384", short.value),
  tone("between-fallbacks", "147454879/503312640"),
  space("163183399/503312640", short.value),
  tone("after-second-fallback", "17/48", value("hundredTwentyEighth", 0, triplet)),
  space("3/8", eighth.value),
  space("7/8", thirtySecond.value),
]);
const offGridGap = quarterLandmark("compensated half-tick spacer with a double-dotted 128th", compensatedPrefix, [
  tone("off-grid-lane-trigger", "3", plainDotted128th.value),
  space("391/128", eighth.value),
  space("455/128", sixteenth.value),
  space("487/128", thirtySecond.value),
  space("503/128", value("sixtyFourth")),
  fraction("511/128", 4, 1),
]);
const sixFourGap = quarterLandmark(
  "double-dotted 128th and 6:4 in the same lane",
  [
    tone("six-four-lane-trigger", "0", plainDotted128th.value),
    space("7/128", eighth.value),
    space("71/128", sixteenth.value),
    space("103/128", thirtySecond.value),
    space("119/128", value("sixtyFourth")),
    fraction("127/128", 4, 1),
  ],
  [
    tone("six-four-note", "3", literalSixFour.value),
    space("583/192", eighth.value),
    space("679/192", sixteenth.value),
    space("727/192", thirtySecond.value),
    space("751/192", value("sixtyFourth")),
    fraction("763/192", 6, 5),
  ],
);

function displayedAt(score: ScoreWindow, onset: string) {
  const cells = score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells;
  const index = cells?.findIndex((cell) => cell.onset === onset) ?? -1;
  const drawing = buildDrawing(score, new Settings());
  const beat = drawing.score.tracks[0]?.staves[0]?.bars[0]?.voices[0]?.beats[index];
  if (!beat) throw new Error(`Missing projected beat at ${onset}.`);
  return beat;
}

async function layOut(score: ScoreWindow, width: number, scale: number) {
  const renderer = createAlphaTabRenderer();
  try {
    return await renderer.layout({ score, width, scale });
  } finally {
    renderer.dispose();
  }
}

function landmarkDelta(layout: Layout, onset: string): number {
  const cells = layout.geometry.cells.filter(
    (cell) => cell.measure === "m1" && cell.voice === 1 && cell.onset === onset,
  );
  expect(cells).toHaveLength(2);
  const systemPieces = new Set<Layout["pieces"][number]>();
  const positions = ["written", "reference"].map((staff) => {
    const [cell, ...duplicates] = cells.filter((cell) => cell.staff === staff);
    if (!cell) throw new Error(`Missing ${staff} landmark at ${onset}.`);
    expect(duplicates).toHaveLength(0);
    expect(cell.event).toBe(`${staff}-landmark`);
    expect(Number.isFinite(cell.x)).toBe(true);
    const lines = layout.geometry.lines.filter((line) => line.staff === staff && line.measure === "m1");
    expect(lines.map(({ view }) => view).sort()).toEqual(["staff", "tab"]);
    for (const { left, right, top } of lines) {
      expect(cell.x).toBeGreaterThan(left);
      expect(cell.x).toBeLessThan(right);
      const [system, ...others] = layout.pieces.filter(({ box }) => top >= box.y && top < box.y + box.height);
      if (!system) throw new Error(`Missing system for ${staff}.`);
      expect(others).toHaveLength(0);
      systemPieces.add(system);
    }
    return cell.x;
  });
  const [written, reference] = positions;
  if (written === undefined || reference === undefined) throw new Error("Missing paired landmarks.");
  expect(systemPieces.size).toBe(1);
  return Math.abs(written - reference);
}

function expectCellAndNoteGeometry(score: ScoreWindow, layout: Layout) {
  for (const { staves } of score.parts) {
    for (const { staff, bars } of staves) {
      for (const { measure, voices } of bars) {
        for (const { voice, cells } of voices) {
          const positions = layout.geometry.cells.filter(
            (cell) => cell.staff === staff && cell.measure === measure && cell.voice === voice,
          );
          expect(positions.map(({ onset }) => onset)).toEqual(cells.map(({ onset }) => onset));
          for (const [index, cell] of cells.entries()) {
            const position = positions[index];
            if (!position) throw new Error(`Missing cell ${staff}/${cell.onset}.`);
            expect(Number.isFinite(position.x)).toBe(true);
            expect(Number.isFinite(position.end)).toBe(true);
            expect(position.end).toBeGreaterThan(position.x);
            const previous = positions[index - 1];
            if (previous) expect(position.x).toBeGreaterThan(previous.x);
            expect(position.event).toBe(cell.kind === "space" ? null : cell.event);
            if (cell.kind === "space") continue;
            const boxes = layout.geometry.notes.filter(({ event }) => event === cell.event);
            if (cell.kind === "rest") {
              expect(boxes).toHaveLength(0);
              continue;
            }
            expect(boxes.map(({ note, view }) => [note, view])).toEqual(
              cell.notes.flatMap(({ note }) => [
                [note, "staff"],
                [note, "tab"],
              ]),
            );
            for (const { box, note, event, view } of boxes) {
              const x = box.x + box.width / 2;
              expect(Math.abs(x - position.x)).toBeLessThan(1);
              expect(noteAt(layout.geometry, x, box.y + box.height / 2)).toMatchObject({ note, event, view });
            }
          }
        }
      }
    }
  }
}

/** Counts filled beam quadrilaterals that span two down-stem heads. */
function beamsBetween(layout: Layout, first: string, last: string, scale: number): number {
  const head = (event: string) => layout.geometry.notes.find((note) => note.event === event && note.view === "staff");
  const left = head(first);
  const right = head(last);
  if (!left || !right) throw new Error(`Missing heads for the beam from ${first} to ${last}.`);
  const path = /<path d=" M([\d.]+),[\d.]+ L([\d.]+),[\d.]+ L[\d.]+,[\d.]+ L[\d.]+,[\d.]+ z"[^>]*>/g;
  return layout.pieces.flatMap(({ svg, box }) =>
    [...svg.matchAll(path)].filter(
      ([, start, end]) =>
        Math.abs(Number(start) + box.x - left.box.x) < 1.5 * scale &&
        Math.abs(Number(end) + box.x - right.box.x) < 1.5 * scale,
    ),
  ).length;
}

describe.each([
  [980, 1],
  [390, 1.25],
])("short rhythms at %i px, scale %s", (width, scale) => {
  test.each(gappedRhythms)(
    "aligns the next attack after shrinking a quarter with a $ticks-tick gap",
    async ({ score, ticks, onset }) => {
      const projection = structuredClone(score);
      const layout = await layOut(score, width, scale);
      expectCellAndNoteGeometry(score, layout);
      expect(landmarkDelta(layout, "1")).toBeLessThan(0.1);
      const space = displayedAt(score, onset);
      expect(space).toMatchObject({ isEmpty: true, dots: 0, duration: 128, displayDuration: ticks });
      expect(displayedAt(score, "1").displayStart).toBe(960);
      expect(score).toEqual(projection);
    },
  );

  test.each([
    { score: quarterWithEighth, first: "1/2", firstTicks: 480, last: "1/2", lastTicks: 480 },
    { score: integerGap, first: "7/64", firstTicks: 480, last: "63/64", lastTicks: 15 },
    { score: tinyGap, first: "0", firstTicks: 1, last: "3879/4000", lastTicks: 29 },
    { score: compensatedGap, first: "0", firstTicks: 1, last: "373/384", lastTicks: 27 },
    { score: offGridGap, first: "0", firstTicks: 1, last: "373/384", lastTicks: 27 },
  ])("keeps the existing gap layout with $score.session", async ({ score, first, firstTicks, last, lastTicks }) => {
    const layout = await layOut(score, width, scale);
    expectCellAndNoteGeometry(score, layout);
    expect(landmarkDelta(layout, "1")).toBeLessThan(0.1);
    expect(displayedAt(score, first).displayDuration).toBe(firstTicks);
    expect(displayedAt(score, last).displayDuration).toBe(lastTicks);
    expect(displayedAt(score, "1").displayStart).toBe(960);
    if (score === offGridGap) expect(displayedAt(score, "511/128").displayDuration).toBe(7);
  });

  test("keeps gaps on the existing rule when the same lane contains an authored 6:4", async () => {
    const layout = await layOut(sixFourGap, width, scale);
    expectCellAndNoteGeometry(sixFourGap, layout);
    expect(displayedAt(sixFourGap, "0").displayDuration).toBe(52.5);
    expect(displayedAt(sixFourGap, "3")).toMatchObject({
      tupletNumerator: 6,
      tupletDenominator: 4,
      displayDuration: 34,
    });
    expect(displayedAt(sixFourGap, "127/128").displayDuration).toBe(7);
    expect(displayedAt(sixFourGap, "1").displayStart).toBe(959.5);
    expect(landmarkDelta(layout, "1")).toBeGreaterThan(0.1);
  });

  test("preserves the aligned attack when an earlier 2.5-tick spacer precedes ambiguous fallbacks", async () => {
    const layout = await layOut(fallbackGap, width, scale);
    expectCellAndNoteGeometry(fallbackGap, layout);
    expect(displayedAt(fallbackGap, "1").displayStart).toBe(960);
    expect(landmarkDelta(layout, "1")).toBeLessThan(0.1);
    expect(displayedAt(fallbackGap, "7/128").displayDuration).toBe(2);
    for (const onset of ["101/384", "163183399/503312640"]) {
      expect(displayedAt(fallbackGap, onset)).toMatchObject({
        isEmpty: true,
        dots: 0,
        duration: 128,
        displayDuration: 30,
      });
    }
  });

  test.each([
    ["plain double-dotted 64th", plainDotted64th, 2, afterLongRun, "7/64", 0xe4e9],
    ["3:2 double-dotted 64th", tripletDotted64th, 3, afterLongRun, "7/96", 0xe4e9],
    ["plain single-dotted 128th", singleDotted, 2, afterShortRun, "3/64", 0xe4ea],
    ["3:2 single-dotted 128th", tripletSingleDotted, 3, afterShortRun, "1/32", 0xe4ea],
  ] as const)(
    "keeps the %s control aligned with a written rest",
    async (name, duration, count, tail, restOnset, restSign) => {
      const score = rhythmPair(name, [{ duration, count, restAt: 1 }, ...tail]);
      const layout = await layOut(score, width, scale);
      expectCellAndNoteGeometry(score, layout);
      expect(layout.geometry.cells.find(({ event }) => event === "written-1")?.onset).toBe(restOnset);
      expect(signsOf(layout).filter(({ code }) => code === restSign)).toHaveLength(1);
      expect(landmarkDelta(layout, "1")).toBeLessThan(0.1);
    },
  );

  test("keeps literal 6:4 outside the 3:2 correction", async () => {
    const drawing = buildDrawing(sixFour, new Settings());
    const [beat] = drawing.score.tracks[0]?.staves[0]?.bars[0]?.voices[0]?.beats ?? [];
    expect(beat).toMatchObject({ tupletNumerator: 6, tupletDenominator: 4, displayDuration: 34 });
    expect(beat?.overrideDisplayDuration).toBeUndefined();
    const layout = await layOut(sixFour, width, scale);
    expectCellAndNoteGeometry(sixFour, layout);
    expect(signsOf(layout).filter(({ code }) => code === 0xe886)).toHaveLength(1);
    expect(landmarkDelta(layout, "1")).toBeGreaterThan(0.1);
  });

  test("aligns plain double-dotted 128ths, including a written rest", async () => {
    const layout = await layOut(plain, width, scale);
    expectCellAndNoteGeometry(plain, layout);
    expect(
      layout.geometry.cells
        .filter(({ staff }) => staff === "written")
        .slice(0, 4)
        .map(({ onset }) => onset),
    ).toEqual(["0", "7/128", "7/64", "21/128"]);
    expect(signsOf(layout).filter(({ code }) => code === 0xe4ea)).toHaveLength(1);
    expect(landmarkDelta(layout, "1")).toBeLessThan(0.1);
  });

  test("draws the dots, rest and tuplet number and groups the stems in a mixed passage", async () => {
    const layout = await layOut(mixedRhythm, width, scale);
    const signs = signsOf(layout);
    expect(signs.filter(({ code }) => code === SIGN.dot)).toHaveLength(7);
    expect(signs.filter(({ code }) => code === 0xe4e6)).toHaveLength(1);
    const marks = signs.filter(({ code }) => code === SIGN.tupletThree).sort((a, b) => a.x - b.x);
    expect(marks).toHaveLength(2);
    const cells = layout.geometry.cells.filter(({ staff }) => staff === "written");
    expect(cells.slice(0, 6).map(({ onset }) => onset)).toEqual(["0", "7/192", "7/96", "7/64", "5/32", "19/96"]);
    const drawing = buildDrawing(mixedRhythm, new Settings());
    const beats = drawing.score.tracks[0]?.staves[0]?.bars[0]?.voices[0]?.beats ?? [];
    for (const [index, [start, end]] of (
      [
        [0, 2],
        [4, 5],
      ] as const
    ).entries()) {
      const mark = marks[index];
      const first = cells[start];
      const last = cells[end];
      if (!mark || !first || !last) throw new Error("Missing a tuplet.");
      expect(mark.x).toBeGreaterThan(first.x);
      expect(mark.x).toBeLessThan(last.x);
      const group = beats[start]?.tupletGroup;
      expect(group?.isFull).toBe(true);
      expect(group?.beats.map(({ index }) => index)).toEqual(beats.slice(start, end + 1).map(({ index }) => index));
    }
    expect(beamsBetween(layout, "written-0", "written-1", scale)).toBe(5);
    expect(beamsBetween(layout, "written-1", "written-2", scale)).toBe(5);
    expect(beamsBetween(layout, "written-4", "written-5", scale)).toBe(4);
  });

  test.each([
    { score: mixedRhythm, onset: "1" },
    { score: denseRhythm, onset: "7/2" },
  ])("aligns $score.session at $onset", async ({ score, onset }) => {
    const layout = await layOut(score, width, scale);
    expectCellAndNoteGeometry(score, layout);
    if (score === denseRhythm) {
      const from = (staff: string) => layout.geometry.cells.filter((cell) => cell.staff === staff);
      expect(
        from("written")
          .slice(94)
          .map(({ onset }) => onset),
      ).toEqual(["329/96", "665/192", "7/2"]);
      expect(
        from("reference")
          .slice(110)
          .map(({ onset }) => onset),
      ).toEqual(["55/16", "111/32", "7/2"]);
    }
    expect(landmarkDelta(layout, onset)).toBeLessThan(0.1);
  });
});
