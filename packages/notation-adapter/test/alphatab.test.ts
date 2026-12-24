import { describe, expect, test, vi } from "vitest";
import type { Cell, Clef, Instrument, Layout, NoteView, ScoreWindow } from "../src/contract.ts";
import { createAlphaTabRenderer, noteAt } from "../src/index.ts";
import {
  accidentalsOf,
  creditsOf,
  finalLinesOf,
  headsOf,
  linePiecesOf,
  linesOf,
  middleOf,
  SIGN,
  signsOf,
  textsOf,
} from "./drawing.ts";
import { alternating, blank, drum, GUITAR, guitar, note, notes, rest, scoreWindow, space, value } from "./scores.ts";

const layOut = (score: ScoreWindow, scale = 1, width = 980): Promise<Layout> =>
  createAlphaTabRenderer().layout({ score, width, scale });

const eighth = value("eighth");
const quarter = value("quarter");
const half = value("half");
const whole = value("whole");
const restOfBar = [space("1", quarter), space("2", quarter), space("3", quarter)];

/** Counts lines and spaces down from the top line of a staff. One is 4.5 pixels. */
const below = (layout: Layout, name: string, measure = "m1", staff = "guitar"): number =>
  (middleOf(layout, name, "staff").y - linesOf(layout, measure, "staff", staff).top) / 4.5;

describe("signs", () => {
  const { eighth, quarter } = { eighth: value("eighth"), quarter: value("quarter") };
  const written = (length: Parameters<typeof value>[0]) => [notes("e1", "0", value(length), note("n1", "G4"))];
  const clarinet = (cells: Cell[], clef: Clef = "treble", meter = { beats: 4, unit: 4 }) => {
    const score = scoreWindow({ kind: "pitched" }, [{ name: "a", clef, key: 0, bars: [[cells]] }]);
    return layOut({ ...score, measures: score.measures.map((head) => ({ ...head, meter })) });
  };

  // Heads and flags by their SMuFL numbers. The stem goes up.
  test.each([
    ["whole", 0xe0a2, null],
    ["half", 0xe0a3, null],
    ["quarter", 0xe0a4, null],
    ["eighth", 0xe0a4, 0xe240],
    ["sixteenth", 0xe0a4, 0xe242],
    ["thirtySecond", 0xe0a4, 0xe244],
    ["sixtyFourth", 0xe0a4, 0xe246],
    ["hundredTwentyEighth", 0xe0a4, 0xe248],
  ] as const)("draws a note of the length %s", async (length, head, flag) => {
    const signs = signsOf(await clarinet(written(length))).map(({ code }) => code);
    expect(signs.filter((code) => code >= 0xe0a0 && code <= 0xe0ff)).toEqual([head]);
    expect(signs.filter((code) => code >= 0xe240 && code <= 0xe25f)).toEqual(flag === null ? [] : [flag]);
  });

  test.each([
    [3, 4],
    [6, 8],
    [2, 2],
  ])("draws the meter %i/%i", async (beats, unit) => {
    const cells = [space("0", eighth), space("1/2", eighth), space("1", quarter)];
    const digits = signsOf(await clarinet(cells, "treble", { beats, unit }))
      .filter(({ code }) => code >= 0xe080 && code <= 0xe089)
      .sort((a, b) => a.y - b.y);
    expect(digits.map(({ code }) => code - 0xe080)).toEqual([beats, unit]);
  });

  // The sign and the line on which it sits, counted down from the top line.
  test.each([
    ["treble", 0xe050, 3],
    ["trebleOctaveDown", 0xe052, 3],
    ["bass", 0xe062, 1],
    ["bassOctaveDown", 0xe064, 1],
    ["alto", 0xe05c, 2],
    ["tenor", 0xe05c, 1],
  ] as const)("draws the clef %s", async (clef, sign, line) => {
    const layout = await clarinet(written("quarter"), clef);
    const found = signsOf(layout).filter(({ code }) => code >= 0xe050 && code <= 0xe06f);
    expect(found.map(({ code }) => code)).toEqual([sign]);
    expect(((found[0]?.y ?? 0) - linesOf(layout, "m1", "staff", "a").top) / 9).toBeCloseTo(line, 0);
  });
});

describe("a guitar", () => {
  const withNote = (tone: NoteView) => layOut(guitar([notes("e1", "0", quarter, tone), ...restOfBar]));

  test("shows one note on the staff and in the tab", async () => {
    const layout = await withNote(note("n1", "E5", { string: 1, fret: 0 }));
    expect(layout.geometry.notes.map(({ note, event, view }) => [note, event, view])).toEqual([
      ["n1", "e1", "staff"],
      ["n1", "e1", "tab"],
    ]);
    // E5 lies in the top space, string 1 is the top line.
    expect(below(layout, "n1")).toBeCloseTo(1);
    expect(middleOf(layout, "n1", "tab").y).toBeCloseTo(linesOf(layout, "m1", "tab").top);
    // Both views center it on the same line.
    const [cell] = layout.geometry.cells;
    expect(middleOf(layout, "n1", "staff").x).toBeCloseTo(cell?.x ?? 0);
    expect(middleOf(layout, "n1", "tab").x).toBeCloseTo(cell?.x ?? 0);
    expect(textsOf(layout).map(({ text }) => text)).toEqual(["1", "0"]);
  });

  test("keeps the head when the same pitch moves to another string", async () => {
    const before = await withNote(note("n1", "F#5", { string: 1, fret: 2 }));
    const after = await withNote(note("n1", "F#5", { string: 2, fret: 7 }));
    for (const layout of [before, after]) {
      expect(below(layout, "n1")).toBeCloseTo(0);
      expect(accidentalsOf(layout)).toEqual([]);
    }
    const { top } = linesOf(after, "m1", "tab");
    expect(middleOf(before, "n1", "tab").y).toBeCloseTo(top);
    expect(middleOf(after, "n1", "tab").y).toBeCloseTo(top + 13);
    expect(textsOf(before).map(({ text }) => text)).toContain("2");
    expect(textsOf(after).map(({ text }) => text)).toContain("7");
  });

  test("has five staff lines above six tab lines in every bar", async () => {
    const layout = await layOut(guitar(blank(), blank()));
    expect(layout.geometry.lines).toHaveLength(4);
    for (const measure of ["m1", "m2"]) {
      expect(linesOf(layout, measure, "staff")).toMatchObject({ count: 5, gap: 9 });
      expect(linesOf(layout, measure, "tab")).toMatchObject({ count: 6, gap: 13 });
    }
    const staff = linesOf(layout, "m1", "staff");
    const tab = linesOf(layout, "m1", "tab");
    expect(tab.top).toBeGreaterThan(staff.top + 4 * 9);
    expect([tab.left, tab.right]).toEqual([staff.left, staff.right]);
    // The second bar begins where the first one ends.
    expect(linesOf(layout, "m2", "staff").left).toBeCloseTo(staff.right);
  });

  test.each([0.75, 1, 2])("reports the lines where they are drawn at scale %s", async (scale) => {
    const layout = await layOut(guitar(blank()), scale);
    const drawn = layout.pieces.flatMap(({ box, svg }) =>
      [...svg.matchAll(/<rect x="\S+" y="(\S+)" width="\S+" height="(\S+)" fill="#A5A5A5"/g)].map(
        ([, y, height]) => box.y + Number(y) + Number(height) / 2,
      ),
    );
    const reported = layout.geometry.lines.flatMap(({ top, gap, count }) =>
      Array.from({ length: count }, (_, index) => top + index * gap),
    );
    expect(drawn).toHaveLength(11);
    for (const [index, y] of drawn.entries()) expect(reported[index]).toBeCloseTo(y);
  });

  test("lets each tone of a chord be hit in both views", async () => {
    // A second, a unison on two strings and frets of one and two digits.
    const tones = [
      note("low", "G4", { string: 4, fret: 5 }),
      note("second", "A4", { string: 3, fret: 2 }),
      note("unison", "E5", { string: 2, fret: 5 }),
      note("top", "E5", { string: 1, fret: 0 }),
      note("bass", "F#4", { string: 5, fret: 9 }),
      note("far", "D4", { string: 6, fret: 10 }),
    ];
    const layout = await layOut(guitar([notes("e1", "0", quarter, ...tones), ...restOfBar]));
    expect(layout.geometry.notes).toHaveLength(12);
    for (const { note: name } of tones) {
      for (const view of ["staff", "tab"] as const) {
        const { x, y } = middleOf(layout, name, view);
        expect(noteAt(layout.geometry, x, y)).toMatchObject({ note: name, event: "e1", view });
      }
    }
    // Every number stands on the line of its string.
    const { top } = linesOf(layout, "m1", "tab");
    const heights = tones.map(({ note: name }) => middleOf(layout, name, "tab").y - top);
    for (const [index, line] of [3, 2, 1, 0, 4, 5].entries()) expect(heights[index]).toBeCloseTo(line * 13);
  });

  test("centers narrow and wide fret numbers of a chord on one line", async () => {
    const chord = [note("wide", "F5", { string: 1, fret: 13 }), note("narrow", "B4", { string: 2, fret: 0 })];
    const layout = await layOut(guitar([notes("e1", "0", quarter, ...chord), ...restOfBar]));
    const x = layout.geometry.cells[0]?.x ?? 0;
    expect(middleOf(layout, "wide", "tab").x).toBeCloseTo(x);
    expect(middleOf(layout, "narrow", "tab").x).toBeCloseTo(x);
    // The left edge of each box is the place where the drawing starts the number.
    for (const [name, text] of [
      ["wide", "13"],
      ["narrow", "0"],
    ] as const) {
      const box = layout.geometry.notes.find(({ note, view }) => note === name && view === "tab")?.box;
      const drawn = textsOf(layout).find((entry) => entry.text === text);
      expect(box?.x).toBeCloseTo(drawn?.x ?? 0);
    }
  });

  test("shows the fret from the capo and the pitch that Rust sent", async () => {
    // With a capo at fret 2 the open string sounds F sharp, although it is tuned to E.
    const tone = note("n1", "F#5", { string: 1, fret: 0 });
    const score = guitar([notes("e1", "0", quarter, tone), ...restOfBar]);
    const parts = score.parts.map((part) => ({ ...part, instrument: { ...GUITAR, capo: 2 } as Instrument }));
    const layout = await layOut({ ...score, parts });
    expect(below(layout, "n1")).toBeCloseTo(0);
    expect(accidentalsOf(layout)).toEqual([]);
    expect(textsOf(layout).map(({ text }) => text)).toEqual(["1", "0"]);
  });
});

describe("notes on one string at one time, which nobody can play", () => {
  const tone = (name: string, written: string, string: number, fret: number) => note(name, written, { string, fret });
  const boxOf = (layout: Layout, name: string) => {
    const found = layout.geometry.notes.find((box) => box.note === name && box.view === "tab");
    if (!found) throw new Error(`${name} has no number.`);
    return found.box;
  };

  /**
   * Compares some notes on one string with the drawing: their numbers stand in
   * a row with air between them, the row is centered on the beat, and each
   * number and each head can be hit.
   */
  function expectRow(layout: Layout, tones: readonly NoteView[], at: number) {
    const tab = linesOf(layout, "m1", "tab");
    const boxes = tones.map(({ note }) => boxOf(layout, note));
    for (const [index, { note: name, stop }] of tones.entries()) {
      const box = boxes[index];
      if (!box || !stop) throw new Error(`${name} has no number.`);
      const line = tab.top + (stop.string - 1) * tab.gap;
      expect(box.y + box.height / 2, name).toBeCloseTo(line);
      const drawn = textsOf(layout).filter(
        ({ x, y }) => Math.abs(x - box.x) < 0.01 && Math.abs(y - line) < tab.gap / 2,
      );
      expect(drawn.map(({ text }) => text)).toEqual([String(stop.fret)]);
      for (const view of ["staff", "tab"] as const) {
        const { x, y } = middleOf(layout, name, view);
        expect(noteAt(layout.geometry, x, y), `${name} in the ${view}`).toMatchObject({ note: name, view });
      }
      const next = boxes[index + 1];
      if (next) expect(next.x - box.x - box.width, `after ${name}`).toBeGreaterThan(tab.gap / 4);
    }
    const [first, last] = [boxes[0], boxes.at(-1)];
    expect(((first?.x ?? 0) + (last?.x ?? 0) + (last?.width ?? 0)) / 2).toBeCloseTo(at);
  }

  test.each([
    ["an open string and a fret", [tone("open", "E5", 1, 0), tone("fretted", "G5", 1, 3)]],
    ["a moved note and the one that was there", [tone("moved", "E5", 2, 5), tone("there", "B4", 2, 0)]],
    ["frets of two digits", [tone("low", "E6", 1, 12), tone("high", "F#6", 1, 14)]],
    ["frets of one and two digits", [tone("wide", "A5", 2, 10), tone("narrow", "C5", 2, 1)]],
    ["the same pitch twice", [tone("one", "E5", 1, 0), tone("two", "E5", 1, 0)]],
    ["three notes", [tone("a", "B4", 2, 0), tone("b", "E5", 2, 5), tone("c", "B5", 2, 12)]],
  ])("stand side by side: %s", async (_, chord) => {
    for (const scale of [0.75, 1, 2.5]) {
      const layout = await layOut(guitar([notes("e1", "0", quarter, ...chord), ...restOfBar]), scale);
      expect(layout.geometry.notes).toHaveLength(2 * chord.length);
      expectRow(layout, chord, layout.geometry.cells[0]?.x ?? 0);
    }
  });

  test("leave the other tones of their chord on the beat", async () => {
    const [moved, there] = [tone("moved", "E5", 2, 5), tone("there", "B4", 2, 0)];
    const others = [tone("above", "F5", 1, 13), tone("below", "G4", 3, 0)];
    const layout = await layOut(guitar([notes("e1", "0", quarter, moved, ...others, there), ...restOfBar]));
    const x = layout.geometry.cells[0]?.x ?? 0;
    expectRow(layout, [moved, there], x);
    for (const { note } of others) expect(middleOf(layout, note, "tab").x).toBeCloseTo(x);
  });

  test("keep their order while a fret changes", async () => {
    const rowOf = async (fret: number, written: string) => {
      const chord = [tone("moved", "E5", 2, 5), tone("there", written, 2, fret)];
      const layout = await layOut(guitar([notes("e1", "0", quarter, ...chord), ...restOfBar]));
      return chord.map(({ note }) => boxOf(layout, note).x);
    };
    expect(await rowOf(7, "F#5")).toEqual(await rowOf(0, "B4"));
  });

  test("stand closer to each other than to the next beat in a dense bar", async () => {
    const length = value("thirtySecond");
    const names = Array.from({ length: 16 }, (_, index) => [`high${index}`, `low${index}`] as const);
    for (const [high, low] of [
      [17, 12],
      [12, 7],
      [7, 0],
    ] as const) {
      const bar = names.map(([one, other], index) =>
        notes(`e${index}`, `${index}/8`, length, tone(one, "E6", 2, high), tone(other, "B5", 2, low)),
      );
      const layout = await layOut(guitar([...bar, space("2", value("half"))]), 2.5, 641);
      const gaps = names.flat().map((name, index, all) => {
        const [here, next] = [boxOf(layout, name), all[index + 1]];
        return next === undefined ? Number.NaN : boxOf(layout, next).x - here.x - here.width;
      });
      const inRow = gaps.filter((_, index) => index % 2 === 0);
      const between = gaps.filter((gap, index) => index % 2 === 1 && !Number.isNaN(gap));
      expect([inRow.length, between.length]).toEqual([16, 15]);
      expect(Math.min(...between) / Math.max(...inRow), `${high} and ${low}`).toBeGreaterThan(1.4);
    }
  });

  test("have no line behind them", async () => {
    const chord = [tone("moved", "E5", 2, 5), tone("there", "B4", 2, 0)];
    const layout = await layOut(guitar([notes("e1", "0", quarter, ...chord), ...restOfBar]));
    const { top, gap } = linesOf(layout, "m1", "tab");
    const [first, last] = chord.map(({ note }) => boxOf(layout, note));
    const pieces = linePiecesOf(layout).filter(({ y }) => Math.abs(y - top - gap) < 1);
    expect(pieces.length).toBeGreaterThan(1);
    const behind = pieces.filter(
      ({ x, width }) => x < (last?.x ?? 0) + (last?.width ?? 0) && x + width > (first?.x ?? 0),
    );
    expect(behind).toEqual([]);
  });

  test("of two voices stand side by side as well", async () => {
    // They meet on string 2 at beats 1 and 3, where each voice has come to another of its cells.
    const [up, down] = [tone("up", "E5", 2, 5), tone("down", "B4", 2, 0)];
    const [high, low] = [tone("high", "F#5", 2, 7), tone("low", "C5", 2, 1)];
    const alone = tone("alone", "D5", 2, 3);
    const voices = [
      [
        notes("a", "0", quarter, up),
        notes("b", "1", quarter, alone),
        notes("c", "2", quarter, high),
        space("3", quarter),
      ],
      [notes("d", "0", half, down), notes("e", "2", half, low)],
    ];
    const layout = await layOut(
      scoreWindow(GUITAR, [{ name: "guitar", clef: "trebleOctaveDown", key: 1, bars: [voices] }]),
    );
    const columnOf = (event: string) => layout.geometry.cells.find((cell) => cell.event === event)?.x ?? 0;
    expectRow(layout, [up, down], columnOf("a"));
    expectRow(layout, [high, low], columnOf("c"));
    expect(middleOf(layout, "alone", "tab").x).toBeCloseTo(columnOf("b"));
    for (const [name, event] of Object.entries({ up: "a", down: "d", high: "c", low: "e" })) {
      const { x, y } = middleOf(layout, name, "tab");
      expect(noteAt(layout.geometry, x, y)?.event).toBe(event);
    }
  });

  test.each([641, 980])("cover nothing beside them in a dense bar of width %s", async (width) => {
    // Two numbers of two digits, one number, and an empty place, eight times.
    const length = value("thirtySecond");
    const cells = Array.from({ length: 32 }, (_, index): Cell => {
      const onset = `${index}/8`;
      const pair = [tone(`${index}a`, "E6", 1, 12), tone(`${index}b`, "F#6", 1, 14)];
      if (index % 4 === 0) return notes(`e${index}`, onset, length, ...pair);
      return index % 4 === 1 ? notes(`e${index}`, onset, length, tone(`${index}`, "G6", 1, 15)) : space(onset, length);
    });
    const layout = await layOut(guitar(cells), 2.5, width);
    const numbers = layout.geometry.notes.filter(({ view }) => view === "tab").sort((a, b) => a.box.x - b.box.x);
    expect(numbers.map(({ note }) => note).slice(0, 4)).toEqual(["0a", "0b", "1", "4a"]);
    expect(numbers).toHaveLength(24);
    for (const [index, { note, box }] of numbers.entries()) {
      expect(noteAt(layout.geometry, box.x + box.width / 2, box.y + box.height / 2)?.note).toBe(note);
      const next = numbers[index + 1]?.box;
      if (next) expect(next.x, `after ${note}`).toBeGreaterThan(box.x + box.width);
    }
    const { top } = linesOf(layout, "m1", "tab");
    for (const { x, event, onset } of layout.geometry.cells) {
      if (event === null) expect(noteAt(layout.geometry, x, top), onset).toBeNull();
    }
  });
});

describe("time", () => {
  test("keeps an empty bar blank", async () => {
    const layout = await layOut(guitar(blank()));
    // Clefs, key, meter and the bracket, but no head and no rest.
    expect(signsOf(layout).map(({ code }) => code)).toEqual([
      SIGN.gClef8vb,
      SIGN.sharp,
      SIGN.four,
      SIGN.four,
      SIGN.tabClef,
      SIGN.bracketTop,
      SIGN.bracketBottom,
    ]);
    expect(layout.geometry.notes).toEqual([]);
    const { cells } = layout.geometry;
    expect(cells.map(({ index, onset, event }) => [index, onset, event])).toEqual([
      [0, "0", null],
      [1, "1", null],
      [2, "2", null],
      [3, "3", null],
    ]);
    // Each empty cell has its own room, up to the bar line.
    for (const { x, end } of cells) expect(end - x).toBeGreaterThan(18);
    expect(cells[3]?.end).toBeCloseTo(linesOf(layout, "m1", "staff").right);
  });

  test("tells a real rest from empty time", async () => {
    const layout = await layOut(guitar([space("0", quarter), rest("e1", "1", quarter), space("2", half)]));
    const rests = signsOf(layout).filter(({ code }) => code >= 0xe4e0 && code <= 0xe4f4);
    expect(rests.map(({ code }) => code)).toEqual([SIGN.restQuarter]);
    expect(layout.geometry.cells.map(({ onset, event }) => [onset, event])).toEqual([
      ["0", null],
      ["1", "e1"],
      ["2", null],
    ]);
    const cell = layout.geometry.cells[1];
    expect(rests[0]?.x).toBeGreaterThan((cell?.x ?? 0) - 9);
    expect(rests[0]?.x).toBeLessThan(cell?.x ?? 0);
  });

  test("gives a gap shorter than a renderer tick its own insertion column", async () => {
    const gap = value("hundredTwentyEighth", 0, { actual: 125, normal: 4 });
    const layout = await layOut(
      guitar([space("0", gap), notes("e1", "1/1000", quarter, note("n1", "E5", { string: 1, fret: 0 }))]),
    );
    const [empty, sounded] = layout.geometry.cells;
    expect(empty).toMatchObject({ onset: "0", event: null });
    expect(sounded).toMatchObject({ onset: "1/1000", event: "e1" });
    expect(empty?.end).toBeGreaterThan(empty?.x ?? Infinity);
    expect(empty?.end).toBe(sounded?.x);
    const signs = signsOf(layout);
    expect(signs.filter(({ code }) => code >= 0xe4e0 && code <= 0xe4f4)).toHaveLength(0);
    expect(signs.filter(({ code }) => code >= 0xe880 && code <= 0xe889)).toHaveLength(0);
  });

  test("keeps a whole note on its beat and centers a whole rest", async () => {
    const tone = note("n1", "A4", { string: 3, fret: 2 });
    const layout = await layOut(guitar(blank(), [notes("e1", "0", whole, tone)], [rest("e2", "0", whole)]));
    const place = (measure: string) => {
      const { left, right } = linesOf(layout, measure, "staff");
      const x = layout.geometry.cells.find((cell) => cell.measure === measure)?.x ?? 0;
      return (x - left) / (right - left);
    };
    expect(place("m2")).toBeLessThan(0.35);
    expect(place("m3")).toBeCloseTo(0.5, 1);
  });

  test("draws dots and triplets", async () => {
    const triplet = value("eighth", 0, { actual: 3, normal: 2 });
    const tone = (name: string) => note(name, "B4", { string: 2, fret: 0 });
    const layout = await layOut(
      guitar([
        notes("e1", "0", value("quarter", 1), tone("n1")),
        notes("e2", "3/2", eighth, tone("n2")),
        notes("e3", "2", triplet, tone("n3")),
        notes("e4", "7/3", triplet, tone("n4")),
        notes("e5", "8/3", triplet, tone("n5")),
        space("3", quarter),
      ]),
    );
    const codes = signsOf(layout).map(({ code }) => code);
    expect(codes.filter((code) => code === SIGN.dot)).toHaveLength(1);
    expect(codes.filter((code) => code === SIGN.tupletThree)).toHaveLength(1);
    const places = layout.geometry.cells.map(({ x }) => x);
    expect(places).toEqual([...places].sort((a, b) => a - b));
    expect(new Set(places).size).toBe(6);
  });
});

describe("spelling", () => {
  // One bar in G major with a note on each beat.
  const spelled = async (...pitches: string[]) => {
    const cells = pitches.map((pitch, index) =>
      notes(`e${index}`, String(index), quarter, note(`n${index}`, pitch, { string: 1, fret: index })),
    );
    const layout = await layOut(guitar(cells));
    return {
      heights: pitches.map((_, index) => Math.round(below(layout, `n${index}`) * 100) / 100),
      signs: accidentalsOf(layout).map(({ code }) => code),
    };
  };

  test.each([
    ["the sharp of the key prints nothing", ["F#5", "F#5"], [0, 0], []],
    ["a natural cancels the key until the bar ends", ["F5", "F5", "F#5"], [0, 0, 0], [SIGN.natural, SIGN.sharp]],
    ["E sharp stays an E", ["E#5"], [1], [SIGN.sharp]],
    ["C flat stays a C", ["Cb5"], [3], [SIGN.flat]],
    ["B sharp stays below C", ["B#4", "C5"], [4, 3], [SIGN.sharp]],
    ["F flat stays an F", ["Fb5"], [0], [SIGN.flat]],
    ["double accidentals", ["Bbb4", "F##5"], [4, 0], [SIGN.doubleFlat, SIGN.doubleSharp]],
    ["another octave needs its own sign", ["F4", "F5"], [7, 0], [SIGN.natural, SIGN.natural]],
  ])("%s", async (_, pitches, heights, signs) => {
    expect(await spelled(...pitches)).toEqual({ heights, signs });
  });

  test("shows what Rust sent even against the tuning", async () => {
    // Fret 7 of string 2 sounds like F sharp. The staff follows the spelling.
    const layout = await layOut(
      guitar([notes("e1", "0", quarter, note("n1", "Gb5", { string: 2, fret: 7 })), ...restOfBar]),
    );
    expect(below(layout, "n1")).toBeCloseTo(-1);
    expect(accidentalsOf(layout).map(({ code }) => code)).toEqual([SIGN.flat]);
    expect(textsOf(layout).map(({ text }) => text)).toEqual(["1", "7"]);
  });
});

describe("two voices", () => {
  const twoVoices = (first: Cell[], second: Cell[], instrument: Instrument = { kind: "pitched" }) =>
    layOut(scoreWindow(instrument, [{ name: "staff", clef: "treble", key: 0, bars: [[first, second]] }]));

  test("boxes the heads where alphaTab moved them apart", async () => {
    // The seconds of beat 1 and beat 3 collide. On beat 2 only one voice sounds.
    const layout = await twoVoices(
      [
        notes("a", "0", quarter, note("upper1", "C#5", { string: 2, fret: 2 })),
        notes("b", "1", quarter, note("alone", "G5", { string: 1, fret: 3 })),
        notes("c", "2", half, note("upper3", "A4", { string: 3, fret: 2 })),
      ],
      [
        notes("d", "0", half, note("lower1", "B4", { string: 3, fret: 4 })),
        notes("e", "2", half, note("lower3", "Bb4", { string: 4, fret: 8 })),
      ],
      GUITAR,
    );
    const heads = headsOf(layout);
    expect(heads).toHaveLength(5);
    const boxes = layout.geometry.notes.filter(({ view }) => view === "staff");
    for (const { note: name, box } of boxes) {
      const isHere = ({ x, y }: { x: number; y: number }) =>
        Math.abs(x - box.x) < 0.01 && Math.abs(y - box.y - box.height / 2) < 0.01;
      expect(heads.filter(isHere), name).toHaveLength(1);
    }
    const [upper, lower] = [middleOf(layout, "upper1", "staff"), middleOf(layout, "lower1", "staff")];
    expect(Math.abs(upper.x - lower.x)).toBeGreaterThan(8);
    // The tab has room for both numbers in one column.
    expect(middleOf(layout, "upper1", "tab").x).toBeCloseTo(middleOf(layout, "lower1", "tab").x);
  });

  test("lets stems follow the pitch while the other voice is empty", async () => {
    // A high note has its stem down. Only music in a second voice turns it up.
    const high = [notes("a", "0", eighth, note("n1", "A5")), space("1/2", eighth), ...restOfBar];
    const flags = async (second: Cell[]) => {
      const layout = await twoVoices(high, second);
      return signsOf(layout).flatMap(({ code }) => (code === SIGN.flagUp || code === SIGN.flagDown ? [code] : []));
    };
    expect(await flags(blank())).toEqual([SIGN.flagDown]);
    expect(await flags([notes("b", "0", whole, note("n2", "E4"))])).toEqual([SIGN.flagUp]);
  });

  test("gives an empty voice its own cells", async () => {
    const layout = await twoVoices([notes("a", "0", whole, note("n1", "C5"))], blank());
    const second = layout.geometry.cells.filter(({ voice }) => voice === 2);
    expect(second.map(({ onset, event }) => [onset, event])).toEqual([
      ["0", null],
      ["1", null],
      ["2", null],
      ["3", null],
    ]);
    const places = second.map(({ x }) => x);
    expect(new Set(places).size).toBe(4);
    expect(places).toEqual([...places].sort((a, b) => a - b));
  });
});

describe("other instruments", () => {
  test("a piano has two staves on one time line and no tab", async () => {
    const layout = await layOut(
      scoreWindow({ kind: "pitched" }, [
        {
          name: "right",
          clef: "treble",
          key: -1,
          bars: [[[notes("e1", "0", half, note("n1", "Bb4")), space("2", half)]]],
        },
        {
          name: "left",
          clef: "bass",
          key: -1,
          bars: [[[notes("e2", "0", half, note("n2", "B2"), note("n3", "G3")), space("2", half)]]],
        },
      ]),
    );
    expect(layout.geometry.lines.map(({ staff, view, count }) => [staff, view, count])).toEqual([
      ["right", "staff", 5],
      ["left", "staff", 5],
    ]);
    // B flat 4 on the middle line, G3 in the top space of the bass and B2 on its second line.
    expect(below(layout, "n1", "m1", "right")).toBeCloseTo(4);
    expect(below(layout, "n3", "m1", "left")).toBeCloseTo(1);
    expect(below(layout, "n2", "m1", "left")).toBeCloseTo(6);
    // The key has B flat. Only the B natural of the left hand needs a sign.
    expect(accidentalsOf(layout).map(({ code }) => code)).toEqual([SIGN.natural]);
    const codes = signsOf(layout).map(({ code }) => code);
    expect(codes).toContain(SIGN.gClef);
    expect(codes).toContain(SIGN.fClef);
    expect(codes).not.toContain(SIGN.tabClef);
    const starts = layout.geometry.cells.filter(({ onset }) => onset === "0").map(({ staff, x }) => [staff, x]);
    expect(starts).toHaveLength(2);
    expect(starts[0]?.[1]).toBeCloseTo(Number(starts[1]?.[1]));
  });

  test("a chord has its stem on the side of its farthest tone", async () => {
    const stemOf = async (...pitches: string[]) => {
      const tones = pitches.map((pitch) => note(pitch, pitch));
      const cells = [notes("e1", "0", eighth, ...tones), space("1/2", eighth), ...restOfBar];
      const staff = { name: "right", clef: "treble", key: 0, bars: [[cells]] } as const;
      const layout = await layOut(scoreWindow({ kind: "pitched" }, [staff]));
      return signsOf(layout).flatMap(({ code }) => (code === SIGN.flagUp || code === SIGN.flagDown ? [code] : []));
    };
    // Seen from the middle line, D4 is five places away, A5 six and F5 four.
    expect(await stemOf("D4", "A5")).toEqual([SIGN.flagDown]);
    expect(await stemOf("F5", "D4")).toEqual([SIGN.flagUp]);
  });

  test("percussion has its clef, usable heads and no tab", async () => {
    const layout = await layOut(
      scoreWindow({ kind: "percussion" }, [
        {
          name: "drums",
          clef: "percussion",
          key: 0,
          bars: [
            [
              [
                notes("e1", "0", quarter, drum("kick", "Kick", 36), drum("hat", "Hi-hat", 42)),
                notes("e2", "1", quarter, drum("snare", "Snare", 38)),
                // Rust may name a sound that no map knows.
                notes("e3", "2", quarter, drum("other", "Thunder sheet", null)),
                space("3", quarter),
              ],
            ],
          ],
        },
      ]),
    );
    const codes = signsOf(layout).map(({ code }) => code);
    expect(codes).toContain(SIGN.percussionClef);
    expect(codes).not.toContain(SIGN.tabClef);
    expect(layout.geometry.lines.map(({ view, count }) => [view, count])).toEqual([["staff", 5]]);
    // The usual places: kick in the bottom space, snare in the third, hi-hat above the staff.
    expect(below(layout, "kick", "m1", "drums")).toBeCloseTo(7);
    expect(below(layout, "snare", "m1", "drums")).toBeCloseTo(3);
    expect(below(layout, "hat", "m1", "drums")).toBeCloseTo(-1);
    expect(below(layout, "other", "m1", "drums")).toBeCloseTo(4);
    const heads = headsOf(layout).map(({ code }) => code);
    expect(heads.sort()).toEqual([SIGN.headBlack, SIGN.headBlack, SIGN.headBlack, SIGN.headX]);
  });

  test("a clarinet shows the written pitch and key that Rust sent", async () => {
    // Sounding E4 in C major is written F sharp 4 in D major. The key has the sharp.
    const layout = await layOut(
      scoreWindow({ kind: "pitched" }, [
        {
          name: "clarinet",
          clef: "treble",
          key: 2,
          bars: [[[notes("e1", "0", quarter, { ...note("n1", "F#4"), midi: 64 }), ...restOfBar]]],
        },
      ]),
    );
    expect(below(layout, "n1", "m1", "clarinet")).toBeCloseTo(7);
    expect(accidentalsOf(layout)).toEqual([]);
    expect(signsOf(layout).filter(({ code }) => code === SIGN.sharp)).toHaveLength(2);
    expect(layout.geometry.notes.map(({ view }) => view)).toEqual(["staff"]);
  });
});

describe("the window", () => {
  const E5 = note("n1", "E5", { string: 1, fret: 0 });
  const bars = (count: number) => Array.from({ length: count }, () => [notes("e1", "0", quarter, E5), ...restOfBar]);
  const part = (count: number) =>
    [{ name: "guitar", clef: "trebleOctaveDown", key: 1, bars: bars(count).map((cells) => [cells]) }] as const;

  test.each([0.75, 1, 2])("has its geometry in the pixels of the drawing at scale %s", async (scale) => {
    const layout = await layOut(guitar(...bars(4)), scale, 980 * scale);
    const [staff, tab] = [linesOf(layout, "m1", "staff"), linesOf(layout, "m1", "tab")];
    expect(staff.gap).toBeCloseTo(9 * scale);
    expect(tab.gap).toBeCloseTo(13 * scale);
    // Each box begins where its head or number is drawn, and lies on its line.
    const heads = headsOf(layout);
    const numbers = textsOf(layout).filter(({ text }) => text === "0");
    const boxes = (view: string) => layout.geometry.notes.filter((note) => note.view === view).map(({ box }) => box);
    expect([heads.length, numbers.length]).toEqual([4, 4]);
    for (const [index, { x, y, width, height }] of boxes("staff").entries()) {
      expect(x).toBeCloseTo(heads[index]?.x ?? 0);
      expect(y + height / 2).toBeCloseTo(heads[index]?.y ?? 0);
      expect(width).toBeCloseTo(10.62 * scale, 1);
    }
    for (const [index, { x, y, height }] of boxes("tab").entries()) {
      expect(x).toBeCloseTo(numbers[index]?.x ?? 0);
      expect(Math.abs(y + height / 2 - (numbers[index]?.y ?? 0))).toBeLessThan(2 * scale);
    }
    // Each note is centered on its cell.
    for (const [index, { x }] of layout.geometry.cells.filter(({ onset }) => onset === "0").entries()) {
      const box = boxes("tab")[index];
      expect((box?.x ?? 0) + (box?.width ?? 0) / 2).toBeCloseTo(x);
    }
    // Everything fits on the page.
    expect(layout.width).toBeLessThanOrEqual(980 * scale + 0.01);
    for (const { right } of layout.geometry.lines) expect(right).toBeLessThanOrEqual(layout.width);
  });

  test("lets only a bar that cannot fit reach over the edge of the page", async () => {
    const warn = vi.spyOn(console, "warn");
    const dense = alternating({ fret: 12, written: "E6" });
    const layout = await layOut(guitar(blank(), dense, blank(), alternating({ fret: 0, written: "E5" })), 2.5, 641);
    const rightOf = (measure: string) => linesOf(layout, measure, "tab").right;
    // The page keeps twelve pixels free at each side.
    for (const measure of ["m1", "m3"]) expect(rightOf(measure)).toBeLessThan(641 - 11);
    // The narrower one of two wide bars comes last, and the drawing still holds the other.
    expect(rightOf("m4")).toBeGreaterThan(641);
    expect(rightOf("m2")).toBeGreaterThan(rightOf("m4") + 100);
    expect(layout.width).toBeCloseTo(rightOf("m2") + 12);
    // No number covers the next one, and the empty 32nd between them takes no more than it needs.
    const numbers = layout.geometry.notes.filter(({ view }) => view === "tab").map(({ box }) => box);
    expect(numbers).toHaveLength(32);
    for (const [index, { x, width }] of numbers.slice(1, 16).entries()) {
      const before = numbers[index];
      const space = x - (before ? before.x + before.width : x);
      expect(space).toBeGreaterThan(0);
      expect(space).toBeLessThan(1.5 * width);
    }
    // alphaTab warns about every bar in which signs overlap.
    expect(warn).not.toHaveBeenCalled();
  });

  test("lets a bar fill the page as soon as it fits", async () => {
    const dense = guitar(alternating({ fret: 12, written: "E6" }));
    const { width: needed } = await layOut(dense, 2, 640);
    expect(needed).toBeGreaterThan(1000);
    for (const [page, width] of [
      [needed - 10, needed],
      [needed + 10, needed + 10],
    ] as const) {
      const layout = await layOut(dense, 2, page);
      expect(layout.width).toBeCloseTo(width, 0);
      // alphaTab rounds the page to whole units of its own, here two pixels.
      expect(Math.abs(width - 12 - linesOf(layout, "m1", "tab").right)).toBeLessThan(2);
    }
  });

  test("starts at bar 241 of 256 with its own numbers and names", async () => {
    const layout = await layOut(scoreWindow(GUITAR, part(16), { first: 241, measureCount: 256 }));
    // Each system starts with the number that its first bar has in the score.
    const numbers = textsOf(layout).filter(({ text }) => text !== "0");
    expect(numbers[0]?.text).toBe("241");
    expect(numbers.length).toBeGreaterThan(2);
    const edge = linesOf(layout, "m241", "staff").left;
    for (const { text } of numbers) expect(linesOf(layout, `m${text}`, "staff").left).toBeCloseTo(edge);
    const measures = new Set(layout.geometry.lines.map(({ measure }) => measure));
    expect([...measures]).toEqual(Array.from({ length: 16 }, (_, index) => `m${241 + index}`));
    expect(layout.geometry.notes).toHaveLength(32);
  });

  test("keeps the credit of alphaTab as alphaTab shows it", async () => {
    const credits = async (count: number, measureCount: number) =>
      creditsOf(await layOut(scoreWindow(GUITAR, part(count), { measureCount }))).length;
    // The rule is about the score, not about the window of it.
    expect(await credits(16, 256)).toBe(1);
    expect(await credits(8, 256)).toBe(1);
    expect(await credits(1, 11)).toBe(1);
    expect(await credits(8, 8)).toBe(0);
  });

  test("keeps the credit in the width of the page when a bar reaches over the edge", async () => {
    const dense = alternating({ fret: 12, written: "E6" });
    const placeOf = async (...first: Cell[][]) => {
      const bars = [...first, blank(), blank()].map((cells) => [cells]);
      const staff = { name: "guitar", clef: "trebleOctaveDown", key: 1, bars } as const;
      const layout = await layOut(scoreWindow(GUITAR, [staff], { measureCount: 256 }), 2.5, 640);
      const [credit, ...more] = creditsOf(layout);
      if (!credit) throw new Error("There is no credit.");
      expect(more).toEqual([]);
      const { x, y, width, height } = credit;
      const covered = headsOf(layout).filter(
        (head) => Math.abs(head.x - x - width / 2) < width / 2 && Math.abs(head.y - y - height / 2) < height / 2,
      );
      expect(covered).toEqual([]);
      return { left: x, right: x + width };
    };
    // It ends at the last bar line of the first line, and the page keeps twelve pixels free there.
    const usual = await placeOf(blank());
    expect(usual.right).toBeCloseTo(640 - 12);
    for (const first of [[dense], [dense, dense], [blank(), dense]]) {
      const { left, right } = await placeOf(...first);
      expect(left).toBeCloseTo(usual.left);
      expect(right).toBeCloseTo(usual.right);
    }
  });

  test("may end between bars of two voices", async () => {
    const cells = [notes("e1", "0", quarter, E5), ...restOfBar];
    const staff = { name: "guitar", clef: "trebleOctaveDown", key: 1, bars: [[cells, blank()]] } as const;
    const layout = await layOut(scoreWindow(GUITAR, [staff], { measureCount: 256 }));
    expect(layout.geometry.lines).toHaveLength(2);
    expect(layout.geometry.cells.map(({ voice }) => voice)).toEqual([1, 1, 1, 1, 2, 2, 2, 2]);
  });

  test("ends with a final bar line only where the score ends", async () => {
    const start = await layOut(scoreWindow(GUITAR, part(4), { first: 1, measureCount: 256 }));
    expect(finalLinesOf(start)).toEqual([]);
    const end = await layOut(scoreWindow(GUITAR, part(4), { first: 253, measureCount: 256 }));
    const { right } = linesOf(end, "m256", "staff");
    const [staff, tab, ...others] = finalLinesOf(end);
    expect(staff).toBeCloseTo(right);
    expect(tab).toBeCloseTo(right);
    expect(others).toEqual([]);
  });

  test("shows no meter where Rust has none, and the next one again", async () => {
    const score = scoreWindow(GUITAR, part(3));
    const measures = score.measures.map((head, index) => (index === 1 ? { ...head, meter: null } : head));
    const layout = await layOut({ ...score, measures });
    // Two digits in bar 1 and two in bar 3.
    expect(signsOf(layout).filter(({ code }) => code === SIGN.four)).toHaveLength(4);
  });

  test("shows bars without any cells", async () => {
    const layout = await layOut(guitar([], blank(), [], []));
    expect(layout.geometry.cells.map(({ measure }) => measure)).toEqual(["m2", "m2", "m2", "m2"]);
    for (const measure of ["m1", "m2", "m3", "m4"]) {
      const { left, right } = linesOf(layout, measure, "tab");
      expect(right - left).toBeGreaterThan(9);
    }
  });
});

describe("a staff without voices", () => {
  // Rust allows it, for example in a part that nobody has written for yet.
  test.each([2, 256])("shows blank bars in a score of %i bars", async (measureCount) => {
    const staff = { name: "guitar", clef: "trebleOctaveDown", key: 1, bars: [[], []] } as const;
    const { geometry } = await layOut(scoreWindow(GUITAR, [staff], { measureCount }));
    expect(geometry.lines.map(({ measure, view }) => `${measure} ${view}`).sort()).toEqual([
      "m1 staff",
      "m1 tab",
      "m2 staff",
      "m2 tab",
    ]);
    expect([geometry.cells, geometry.notes]).toEqual([[], []]);
  });
});

describe("the renderer", () => {
  test("answers the same request with the same drawing", async () => {
    const renderer = createAlphaTabRenderer();
    const request = { score: guitar(blank(), blank()), width: 700, scale: 1 };
    const first = await renderer.layout(request);
    expect(await renderer.layout(request)).toEqual(first);
  });

  test("brings the style of the music font with every piece", async () => {
    const { pieces } = await layOut(guitar(blank()));
    for (const { svg } of pieces) expect(svg).toMatch(/^<svg [^>]*font-family:Bravura;font-size:36px/);
  });

  test("passes on an error of alphaTab", async () => {
    const score = scoreWindow({ kind: "pitched" }, [
      { name: "staff", clef: "treble", key: 12, bars: [[[notes("e1", "0", whole, note("n1", "C4"))]]] },
    ]);
    await expect(layOut(score)).rejects.toThrow(TypeError);
  });

  test("rejects a layout without any room", async () => {
    vi.spyOn(console, "warn").mockReturnValue();
    const layout = createAlphaTabRenderer().layout({ score: guitar(blank()), width: 0, scale: 1 });
    await expect(layout).rejects.toThrow("no geometry");
    vi.restoreAllMocks();
  });

  test("rejects a layout after it is disposed", async () => {
    const renderer = createAlphaTabRenderer();
    renderer.dispose();
    await expect(renderer.layout({ score: guitar(blank()), width: 700, scale: 1 })).rejects.toThrow("disposed");
  });
});
