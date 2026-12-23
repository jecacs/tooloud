import { afterEach, beforeAll, describe, expect, test, vi } from "vitest";
import type { Cell, Layout, ScoreWindow, View } from "../src/contract.ts";
import { createAlphaTabRenderer, linesAt, placeAt } from "../src/index.ts";
import { linesOf, middleOf } from "./drawing.ts";
import { GUITAR, manyBars, note, notes, scoreWindow, space, value } from "./scores.ts";

const LENGTH = 256;
const music = manyBars(LENGTH);

/** The window that shows some bars of the long score. */
const windowOf = (first: number, count: number, bars: readonly Cell[][] = music): ScoreWindow =>
  scoreWindow(
    GUITAR,
    [
      {
        name: "guitar",
        clef: "trebleOctaveDown",
        key: 1,
        bars: bars.slice(first - 1, first - 1 + count).map((cells) => [cells]),
      },
    ],
    { first, measureCount: LENGTH },
  );

const layOut = (score: ScoreWindow, renderer = createAlphaTabRenderer()): Promise<Layout> =>
  renderer.layout({ score, width: 980, scale: 1 });

/** What a bar shows, without its horizontal places. They follow the line breaks. */
function barOf(layout: Layout, bar: number) {
  const measure = `m${bar}`;
  const inView = (view: View) => {
    const { top, gap, count } = linesOf(layout, measure, view);
    const heads = layout.geometry.notes
      .filter((box) => box.view === view && box.event.startsWith(`${bar} at `))
      .map(({ note, event, box }) => ({ note, event, height: Math.round((box.y - top) * 1000) / 1000 }));
    return { gap, count, heads };
  };
  const cells = layout.geometry.cells.filter((cell) => cell.measure === measure);
  return {
    staff: inView("staff"),
    tab: inView("tab"),
    cells: cells.map(({ index, onset, event }) => ({ index, onset, event })),
    rises: cells.every(({ x, end }, index) => x < end && end === (cells[index + 1]?.x ?? end)),
  };
}

describe("a window of 16 bars", () => {
  let all: Layout;
  beforeAll(async () => {
    all = await layOut(windowOf(1, LENGTH));
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  test.each([1, 241])("from bar %i shows what the whole score shows there", async (first) => {
    const layout = await layOut(windowOf(first, 16));
    for (let bar = first; bar < first + 16; bar++) {
      const shown = barOf(layout, bar);
      expect(shown, `bar ${bar}`).toEqual(barOf(all, bar));
      expect(shown.rises, `bar ${bar}`).toBe(true);
    }
    // The comparison is not empty. There are bars of six tones, of five, of one and of none.
    const kinds = Array.from({ length: 16 }, (_, index) => barOf(layout, first + index).tab.heads.length);
    expect(new Set(kinds)).toEqual(new Set([6, 5, 1, 0]));
  });

  test("takes clicks at the height of its low notes for the staff", async () => {
    const layout = await layOut(windowOf(1, 16));
    const { geometry } = layout;
    // G3, B3, D4, C4 and the open low E, which lies nearer to string 1 than to the staff.
    const places: [string, number][] = [
      ["1a", -5],
      ["1b", -3],
      ["1c", -1],
      ["2a", -2],
      ["5a", -7],
      ["6a", -5],
      ["10a", -7],
      ["15a", -7],
      ["16a", -5],
    ];
    for (const [name, place] of places) {
      const { y } = middleOf(layout, name, "staff");
      const measure = `m${Number.parseInt(name, 10)}`;
      const cells = geometry.cells.filter((cell) => cell.measure === measure);
      expect(cells.length).toBeGreaterThan(0);
      // A new note may go anywhere in the bar.
      for (const { x } of cells) {
        const lines = linesAt(geometry, x, y);
        expect(lines, `${name} at ${x}`).toMatchObject({ view: "staff", measure });
        expect(lines && placeAt(lines, y)).toBe(place);
      }
    }
  });

  test.each([
    { first: 1, edited: 2 },
    { first: 241, edited: 255 },
  ])("is the same as a fresh layout after an edit in bar $edited", async ({ first, edited }) => {
    // alphaTab writes the outline of its credit in another order each time. The
    // area stays the same. With fixed random numbers the text does too.
    vi.spyOn(Math, "random").mockReturnValue(0.5);
    const tone = note("new", "E5", { string: 1, fret: 0 });
    const changed = music.with(edited - 1, [
      notes(`${edited} at 0`, "0", value("quarter"), tone),
      space("1", value("quarter")),
      space("2", value("half")),
    ]);
    const renderer = createAlphaTabRenderer();
    const before = await layOut(windowOf(first, 16), renderer);
    const after = await layOut(windowOf(first, 16, changed), renderer);
    expect(after).toEqual(await layOut(windowOf(first, 16, changed)));
    expect(after).not.toEqual(before);
    expect(barOf(after, edited).tab.heads).toMatchObject([{ note: "new" }]);
    // Undo brings the first drawing back.
    expect(await layOut(windowOf(first, 16), renderer)).toEqual(before);
  });
});
