import { afterEach, beforeAll, describe, expect, test, vi } from "vitest";
import type { Cell, Layout, ScoreWindow, View } from "../src/contract.ts";
import { cellAt, createAlphaTabRenderer, linesAt, noteAt, placeAt, stringAt } from "../src/index.ts";
import { headsOf, linesOf, middleOf, SIGN, textsOf } from "./drawing.ts";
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

function expectSameMusic(window: Layout, full: Layout, first: number) {
  for (let bar = first; bar < first + 16; bar++) {
    const shown = barOf(window, bar);
    expect(shown, `bar ${bar}`).toEqual(barOf(full, bar));
    expect(shown.rises, `bar ${bar}`).toBe(true);
  }
}

/** Probe each drawing at the ink of the first note, using its written pitch and stop. */
function expectFirstNoteHit(
  layout: Layout,
  bar: number,
  { name, place, string, fret, sign }: { name: string; place: number; string: number; fret: number; sign: number },
) {
  const measure = `m${bar}`;
  const staff = linesOf(layout, measure, "staff");
  const tab = linesOf(layout, measure, "tab");
  const staffY = staff.top + (4 - place / 2) * staff.gap;
  const tabY = tab.top + (string - 1) * tab.gap;
  const head = headsOf(layout).find(
    ({ code, x, y }) => code === sign && x >= staff.left && x < staff.right && Math.abs(y - staffY) < 0.01,
  );
  const number = textsOf(layout).find(
    ({ text, x, y }) => text === String(fret) && x >= tab.left && x < tab.right && Math.abs(y - tabY) < 2,
  );
  if (!head || !number) throw new Error(`Missing the drawn head or fret for ${name} in bar ${bar}.`);

  const event = `${bar} at 0`;
  for (const [view, { x, y }] of [
    ["staff", head],
    ["tab", number],
  ] as const) {
    // Both signs start at their left edge. Three pixels in lies inside the head or single digit at scale 1.
    expect(noteAt(layout.geometry, x + 3, y), `${name} in ${view}`).toMatchObject({ note: name, event, view });
    expect(cellAt(layout.geometry, "guitar", 1, measure, x + 3)).toMatchObject({ measure, onset: "0", event });
  }
  return { staff: head.y, tab: number.y };
}

/** The edited fixture leaves its last half empty. Probe it at the same fraction of each bar. */
function expectTrailingSpaceHit(layout: Layout, bar: number, anchor: Record<View, number>) {
  const { geometry } = layout;
  const measure = `m${bar}`;
  for (const view of ["staff", "tab"] as const) {
    const { left, right, gap } = linesOf(layout, measure, view);
    const x = left + 0.9 * (right - left);
    // From the drawn E5 down to the middle line, or from the drawn open fret down to string 3.
    const y = anchor[view] + (view === "staff" ? 1.5 : 2) * gap;
    expect(noteAt(geometry, x, y)).toBeNull();
    const lines = linesAt(geometry, x, y);
    expect(lines).toMatchObject({ staff: "guitar", measure, view });
    expect(lines && (view === "staff" ? placeAt(lines, y) : stringAt(lines, y))).toBe(view === "staff" ? 4 : 3);
    expect(cellAt(geometry, "guitar", 1, measure, x)).toMatchObject({ measure, index: 2, onset: "2", event: null });
  }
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
    expectSameMusic(layout, all, first);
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
    { first: 1, edited: 2, original: { name: "2a", place: -2, string: 5, fret: 3, sign: SIGN.headBlack } },
    { first: 241, edited: 255, original: { name: "255a", place: -7, string: 6, fret: 0, sign: SIGN.headWhole } },
  ])("agrees with fresh layouts after editing bar $edited", async ({ first, edited, original }) => {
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
    const full = await layOut(windowOf(1, LENGTH, changed));
    expect(after).toEqual(await layOut(windowOf(first, 16, changed)));
    expect(after).not.toEqual(before);
    expect(barOf(after, edited).tab.heads).toMatchObject([{ note: "new" }]);
    expectSameMusic(after, full, first);
    for (const layout of [after, full]) {
      // E5 is the top space, and open string 1 is the top TAB line.
      const anchor = expectFirstNoteHit(layout, edited, {
        name: "new",
        place: 7,
        string: 1,
        fret: 0,
        sign: SIGN.headBlack,
      });
      expectTrailingSpaceHit(layout, edited, anchor);
    }

    const undone = await layOut(windowOf(first, 16), renderer);
    expect(undone).toEqual(before);
    expectSameMusic(undone, all, first);
    for (const layout of [undone, all]) expectFirstNoteHit(layout, edited, original);
  });
});
