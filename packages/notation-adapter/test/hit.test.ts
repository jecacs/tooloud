import { afterAll, describe, expect, test } from "vitest";
import type { CellBox, Geometry, Layout, LinesBox, NoteBox } from "../src/contract.ts";
import { cellAt, createAlphaTabRenderer, linesAt, noteAt, placeAt, roomOf, stringAt } from "../src/index.ts";
import { creditsOf, headsOf, linesOf, middleOf, textsOf } from "./drawing.ts";
import {
  alternating,
  blank,
  GUITAR,
  guitar,
  note as named,
  notes,
  pitch,
  scoreWindow,
  space,
  value,
} from "./scores.ts";

// Two bars of a guitar: the staff lies from 100 to 140, the tab from 200 to 265.
const staff: LinesBox = { staff: "g", measure: "m1", view: "staff", left: 50, right: 250, top: 100, gap: 10, count: 5 };
const tab: LinesBox = { ...staff, view: "tab", top: 200, gap: 13, count: 6 };
const nextStaff: LinesBox = { ...staff, measure: "m2", left: 250, right: 400 };
const nextTab: LinesBox = { ...tab, measure: "m2", left: 250, right: 400 };

const cell = (index: number, x: number, end: number, change: Partial<CellBox> = {}): CellBox => ({
  staff: "g",
  voice: 1,
  measure: "m1",
  index,
  onset: String(index),
  event: null,
  x,
  end,
  ...change,
});
const note = (name: string, view: "staff" | "tab", x: number, y: number): NoteBox => ({
  note: name,
  event: "e1",
  view,
  box: { x, y, width: 12, height: 10 },
});

const geometry: Geometry = {
  lines: [staff, tab, nextStaff, nextTab],
  cells: [
    cell(0, 100, 150, { event: "e1" }),
    cell(1, 150, 200),
    cell(2, 200, 250),
    cell(0, 120, 250, { voice: 2, onset: "1/2" }),
    cell(0, 260, 400, { measure: "m2" }),
  ],
  notes: [note("G4", "staff", 94, 125), note("B4", "staff", 94, 115), note("G4", "tab", 94, 221)],
};

const electricStrings = [
  ...GUITAR.strings,
  { string: 7, open: pitch("B1"), midi: 35 },
  { string: 8, open: pitch("F#1"), midi: 30 },
  { string: 9, open: pitch("C#1"), midi: 25 },
];

const electric = (count: number) => ({
  ...GUITAR,
  electricGuitar: true,
  strings: electricStrings.slice(0, count),
});

const lowPositions = [
  { count: 7, place: -10, written: "B2" },
  { count: 8, place: -13, written: "F#2" },
  { count: 9, place: -16, written: "C#2" },
] as const;

const customElectric = (count: number, ...changes: readonly { string: number; open: string; midi: number }[]) => ({
  ...electric(count),
  highestFret: 24,
  strings: electricStrings.slice(0, count).map((open) => {
    const changed = changes.find(({ string }) => string === open.string);
    return changed ? { ...changed, open: pitch(changed.open) } : open;
  }),
});

/** A C major ladder, whose bottom staff line is written E4 (diatonic height 30). */
function electricWindow(
  instrument: ReturnType<typeof electric>,
  low: number,
  high: number,
  bars = [blank()],
  withLadder = true,
) {
  const score = scoreWindow(instrument, [
    { name: "electric", clef: "trebleOctaveDown", key: 0, bars: bars.map((cells) => [cells]) },
  ]);
  const [part] = score.parts;
  const [staff] = part?.staves ?? [];
  if (!part || !staff) throw new Error("Missing the electric staff.");
  const ladder = Array.from({ length: high - low + 1 }, (_, index) => {
    const place = low + index;
    const height = 30 + place;
    const octave = Math.floor(height / 7);
    return { place, pitch: pitch(`${"CDEFGAB"[height - octave * 7]}${octave}`) };
  });
  return {
    ...score,
    parts: [
      {
        ...part,
        staves: [{ ...staff, bars: staff.bars.map((bar) => ({ ...bar, ladder: withLadder ? ladder : [] })) }],
      },
    ],
  };
}

test.each([
  { name: "fret 24 on string 1", instrument: customElectric(6), low: -7, high: 21, place: 21 },
  {
    name: "open string 6 in Drop D",
    instrument: customElectric(6, { string: 6, open: "D2", midi: 38 }),
    low: -8,
    high: 21,
    place: -8,
  },
  {
    name: "open ninth string dropped to B0",
    instrument: customElectric(9, { string: 9, open: "B0", midi: 23 }),
    low: -17,
    high: 21,
    place: -17,
  },
])("finds $name in an empty electric staff", async ({ instrument, low, high, place }) => {
  const renderer = createAlphaTabRenderer();
  try {
    const layout = await renderer.layout({ score: electricWindow(instrument, low, high), width: 900, scale: 1 });
    const staff = linesOf(layout, "m1", "staff", "electric");
    const x = layout.geometry.cells[0]?.x ?? -1;
    const center = yAtPlace(staff, place);
    for (const offset of [-0.24, 0, 0.24]) {
      const y = center + offset * staff.gap;
      expect(meaningOf(layout, x, y), `place ${place} at offset ${offset}`).toEqual(["electric", "m1", place]);
    }
  } finally {
    renderer.dispose();
  }
});

const electricRanges = [
  {
    name: "Drop D",
    instrument: customElectric(6, { string: 6, open: "D2", midi: 38 }),
    low: { place: -8, written: "D3", string: 6, fret: 0 },
    high: { place: 21, written: "E7", string: 1, fret: 24 },
  },
  {
    name: "nine strings dropped to B0",
    instrument: customElectric(9, { string: 9, open: "B0", midi: 23 }),
    low: { place: -17, written: "B1", string: 9, fret: 0 },
    high: { place: 21, written: "E7", string: 1, fret: 24 },
  },
  {
    name: "a crossed tuning with the middle string lowest",
    instrument: customElectric(6, { string: 3, open: "C2", midi: 36 }),
    low: { place: -9, written: "C3", string: 3, fret: 0 },
    high: { place: 21, written: "E7", string: 1, fret: 24 },
  },
  {
    name: "six strings all tuned to C0",
    instrument: customElectric(6, ...GUITAR.strings.map(({ string }) => ({ string, open: "C0", midi: 12 }))),
    low: { place: -23, written: "C1", string: 6, fret: 0 },
    high: { place: -9, written: "C3", string: 1, fret: 24 },
  },
  {
    name: "both MIDI endpoints on middle strings",
    instrument: customElectric(6, { string: 3, open: "C-1", midi: 0 }, { string: 5, open: "G6", midi: 91 }),
    low: { place: -30, written: "C0", string: 3, fret: 0 },
    high: { place: 37, written: "G9", string: 5, fret: 24 },
  },
];

const yAtPlace = ({ top, gap, count }: LinesBox, place: number) => top + (count - 1 - place / 2) * gap;

function expectElectricReach(layout: Layout, staff: LinesBox, tab: LinesBox, x: number, low: number, high: number) {
  expect(yAtPlace(staff, high) - 0.24 * staff.gap).toBeGreaterThan(0);
  expect(yAtPlace(staff, low) + 0.24 * staff.gap).toBeLessThan(tab.top - tab.gap / 2);
  for (const place of [low, high]) {
    for (const offset of [-0.24, 0, 0.24]) {
      const y = yAtPlace(staff, place) + offset * staff.gap;
      expect(meaningOf(layout, x, y), `${staff.measure} at place ${place} + ${offset}`).toEqual([
        staff.staff,
        staff.measure,
        place,
      ]);
      expect(noteAt(layout.geometry, x, y)).toBeNull();
    }
  }
  for (const string of [1, tab.count]) {
    for (const offset of [-0.49, 0, 0.49]) {
      const y = tab.top + (string - 1 + offset) * tab.gap;
      expect(meaningOf(layout, x, y)).toEqual([tab.staff, tab.measure, `string ${string}`]);
    }
  }
}

describe.each([1, 1.25, 2])("configurable electric guitar at scale %s", (scale) => {
  const renderer = createAlphaTabRenderer();
  afterAll(() => renderer.dispose());

  test.each(electricRanges)("clears the staff and linked TAB for $name", async ({ instrument, low, high }) => {
    const bars = Array.from({ length: 12 }, () => blank());
    const makeScore = (withLadder: boolean) => {
      const score = electricWindow(instrument, low.place, high.place, bars, withLadder);
      return {
        ...score,
        measures: score.measures.map((head, index) => (index === 0 ? { ...head, section: "Verse" } : head)),
      };
    };
    const width = 660;
    for (const withLadder of [true, false]) {
      const score = makeScore(withLadder);
      const layout = await renderer.layout({ score, width, scale });
      expect(layout.geometry.notes).toEqual([]);
      expect(headsOf(layout)).toEqual([]);
      const staves = layout.geometry.lines.filter(({ view }) => view === "staff");
      expect(new Set(staves.map(({ top }) => top)).size).toBeGreaterThanOrEqual(2);
      const first = linesOf(layout, "m1", "staff", "electric");
      const firstReach = yAtPlace(first, high.place) - first.gap / 4;
      const labelCeiling = Math.min(first.top, firstReach);
      const [credit] = creditsOf(layout);
      expect(credit && credit.y + credit.height).toBeLessThan(labelCeiling);
      const labels = textsOf(layout).filter(({ text }) => text === "Verse" || text === "1");
      expect(labels.map(({ text }) => text).sort()).toEqual(["1", "Verse"]);
      for (const label of labels) expect(label.y).toBeLessThan(labelCeiling);

      for (const staff of staves) {
        const tab = linesOf(layout, staff.measure, "tab", staff.staff);
        const x = (tab.left + tab.right) / 2;
        expectElectricReach(layout, staff, tab, x, low.place, high.place);
        const previous = layout.geometry.lines.findLast(
          (lines) => lines.view === "tab" && lines.left <= x && x < lines.right && lines.top < staff.top,
        );
        if (previous) {
          const lastString = previous.top + (previous.count - 1 + 0.49) * previous.gap;
          expect(yAtPlace(staff, high.place) - 0.24 * staff.gap).toBeGreaterThan(lastString);
          expect(meaningOf(layout, x, lastString)).toEqual([
            previous.staff,
            previous.measure,
            `string ${previous.count}`,
          ]);
        }
      }
      const beyond = Math.min(first.top - 5.01 * first.gap, firstReach - 0.01 * first.gap);
      expect(linesAt(layout.geometry, (first.left + first.right) / 2, beyond)).toBeNull();
    }

    bars[0] = [
      notes("high", "0", value("quarter"), named("fret 24", high.written, { string: high.string, fret: high.fret })),
      ...blank().slice(1),
    ];
    bars[bars.length - 1] = [
      notes("low", "0", value("quarter"), named("open", low.written, { string: low.string, fret: low.fret })),
      ...blank().slice(1),
    ];
    const layout = await renderer.layout({ score: makeScore(true), width, scale });
    expect(layout.geometry.notes).toHaveLength(4);
    expect(headsOf(layout)).toHaveLength(2);
    const first = linesOf(layout, "m1", "staff", "electric");
    const highHead = middleOf(layout, "fret 24", "staff");
    const [credit] = creditsOf(layout);
    expect(credit && credit.y + credit.height).toBeLessThan(Math.min(first.top, highHead.y - first.gap / 4));
    for (const [bar, event, name, stop] of [
      ["m1", "high", "fret 24", high],
      ["m12", "low", "open", low],
    ] as const) {
      const staff = linesOf(layout, bar, "staff", "electric");
      const tab = linesOf(layout, bar, "tab", "electric");
      const head = headsOf(layout).find(
        ({ x, y }) => x >= staff.left && x < staff.right && Math.abs(y - yAtPlace(staff, stop.place)) < 0.01,
      );
      const number = textsOf(layout).find(
        ({ text, x, y }) =>
          text === String(stop.fret) &&
          x >= tab.left &&
          x < tab.right &&
          Math.abs(y - (tab.top + (stop.string - 1) * tab.gap)) < 2 * scale,
      );
      if (!head || !number) throw new Error(`Missing linked ink of ${name} in ${bar}.`);
      for (const [view, { x, y }] of [
        ["staff", head],
        ["tab", number],
      ] as const) {
        expect(noteAt(layout.geometry, x + 3 * scale, y)).toMatchObject({ note: name, event, view });
      }
      const vacant = layout.geometry.cells.find(({ measure, onset }) => measure === bar && onset === "2");
      if (!vacant) throw new Error(`Missing the empty beat of ${bar}.`);
      expectElectricReach(layout, staff, tab, vacant.x, low.place, high.place);
    }
  });
});

test.each([1, 1.25, 2])("keeps an adjacent ordinary guitar's TAB clear at scale %s", async (scale) => {
  const renderer = createAlphaTabRenderer();
  try {
    const bars = Array.from({ length: 12 }, () => blank());
    const ordinary = guitar(...bars);
    const electric = electricWindow(
      customElectric(6, { string: 3, open: "C-1", midi: 0 }, { string: 5, open: "G6", midi: 91 }),
      -30,
      37,
      bars,
    );
    const width = 660;
    const separate = await renderer.layout({ score: ordinary, width, scale });
    const joined = await renderer.layout({
      score: {
        ...ordinary,
        parts: [...ordinary.parts, ...electric.parts.map((part) => ({ ...part, part: "p2" }))],
      },
      width,
      scale,
    });
    const initialStaff = linesOf(separate, "m1", "staff");
    const initialTab = linesOf(separate, "m1", "tab");
    const initialGap = initialTab.top - initialStaff.top;
    for (const { measure } of joined.geometry.lines.filter(
      ({ view, staff }) => view === "staff" && staff === "guitar",
    )) {
      const plain = linesOf(joined, measure, "staff");
      const plainTab = linesOf(joined, measure, "tab");
      const staff = linesOf(joined, measure, "staff", "electric");
      const tab = linesOf(joined, measure, "tab", "electric");
      const x = (tab.left + tab.right) / 2;
      expect(plainTab.top - plain.top).toBeCloseTo(initialGap);
      const lastString = plainTab.top + (plainTab.count - 1 + 0.49) * plainTab.gap;
      expect(meaningOf(joined, x, lastString)).toEqual(["guitar", measure, "string 6"]);
      expect(lastString).toBeLessThan(yAtPlace(staff, 37) - 0.24 * staff.gap);
      expectElectricReach(joined, staff, tab, x, -30, 37);
    }
  } finally {
    renderer.dispose();
  }
});

test("reserves the written low place from the issued ladder when its spelling differs from the tuning", async () => {
  const instrument = customElectric(6, { string: 3, open: "C0", midi: 12 });
  const base = electricWindow(instrument, -23, 21);
  const score = {
    ...base,
    parts: base.parts.map((part) => ({
      ...part,
      staves: part.staves.map((staff) => ({
        ...staff,
        bars: staff.bars.map((bar) => ({
          ...bar,
          writtenKey: 7,
          ladder: [
            { place: -24, pitch: pitch("B#0") },
            ...bar.ladder.map(({ place, pitch }) => ({ place, pitch: { ...pitch, alteration: 1 } })),
          ],
        })),
      })),
    })),
  };
  const renderer = createAlphaTabRenderer();
  try {
    const layout = await renderer.layout({ score, width: 660, scale: 1 });
    const staff = linesOf(layout, "m1", "staff", "electric");
    const tab = linesOf(layout, "m1", "tab", "electric");
    expectElectricReach(layout, staff, tab, (staff.left + staff.right) / 2, -24, 21);
    expect(staff.lowestLedger).toBeCloseTo(yAtPlace(staff, -24) + staff.gap / 4);
  } finally {
    renderer.dispose();
  }
});

describe("linesAt", () => {
  test.each([0.75, 1, 1.25, 1.5625, 2, 2.5])(
    "leaves blank low ledger positions above TAB at scale %s",
    async (scale) => {
      const renderer = createAlphaTabRenderer();
      try {
        const layout = await renderer.layout({ score: guitar(blank()), width: 900, scale });
        const { geometry } = layout;
        const staff = linesOf(layout, "m1", "staff");
        const tab = linesOf(layout, "m1", "tab");
        const x = (staff.left + staff.right) / 2;
        const bottom = staff.top + (staff.count - 1) * staff.gap;
        // F3 and E3 occupy adjacent half-spaces below the bottom line of treble clef.
        for (const place of [-6, -7]) {
          const center = bottom - (place * staff.gap) / 2;
          for (const offset of [-0.24, 0, 0.24]) {
            const y = center + offset * staff.gap;
            expect(linesAt(geometry, x, y)).toBe(staff);
            expect(placeAt(staff, y)).toBe(place);
          }
        }
        // String 1 still accepts the same half-gap above its center as all other strings.
        for (const offset of [-0.49, 0, 0.49]) {
          const y = tab.top + offset * tab.gap;
          expect(linesAt(geometry, x, y)).toBe(tab);
          expect(stringAt(tab, y)).toBe(1);
        }
      } finally {
        renderer.dispose();
      }
    },
  );

  describe.each([0.75, 1, 1.25, 1.5625, 2, 2.5])("electric guitar at scale %s", (scale) => {
    test.each(lowPositions)("leaves $written and the outer strings clickable on $count strings", async (preset) => {
      const renderer = createAlphaTabRenderer();
      const score = scoreWindow(electric(preset.count), [
        { name: "electric", clef: "trebleOctaveDown", key: 1, bars: [[blank()]] },
      ]);
      try {
        const layout = await renderer.layout({ score, width: 900, scale });
        const { geometry } = layout;
        const staff = linesOf(layout, "m1", "staff", "electric");
        const tab = linesOf(layout, "m1", "tab", "electric");
        const x = (staff.left + staff.right) / 2;
        const bottom = staff.top + (staff.count - 1) * staff.gap;
        expect(tab.count).toBe(preset.count);
        for (const { place, written } of lowPositions.slice(0, preset.count - 6).reverse()) {
          const center = bottom - (place * staff.gap) / 2;
          for (const offset of [-0.24, 0, 0.24]) {
            const y = center + offset * staff.gap;
            expect(linesAt(geometry, x, y)?.view, `${written} at ${offset} on ${preset.count} strings`).toBe("staff");
            expect(placeAt(staff, y)).toBe(place);
          }
        }
        for (const string of [1, preset.count]) {
          for (const offset of [-0.49, 0, 0.49]) {
            const y = tab.top + (string - 1 + offset) * tab.gap;
            expect(linesAt(geometry, x, y)).toBe(tab);
            expect(stringAt(tab, y)).toBe(string);
          }
        }
      } finally {
        renderer.dispose();
      }
    });

    test.each(lowPositions)(
      "links $written on string $count and leaves nearby lines to their own bars",
      async (preset) => {
        const renderer = createAlphaTabRenderer();
        const empty = Array.from({ length: 12 }, () => [blank()]);
        const quarter = value("quarter");
        const open = named("open", preset.written, { string: preset.count, fret: 0 });
        const played = [notes("bass", "0", quarter, open), ...blank().slice(1)];
        const score = scoreWindow(electric(preset.count), [
          { name: "above", clef: "trebleOctaveDown", key: 1, bars: empty },
          { name: "electric", clef: "trebleOctaveDown", key: 1, bars: [...empty.slice(0, -1), [played]] },
        ]);
        try {
          const layout = await renderer.layout({ score, width: 900, scale });
          const { geometry } = layout;
          const staff = linesOf(layout, "m12", "staff", "electric");
          const tab = linesOf(layout, "m12", "tab", "electric");
          const head = middleOf(layout, "open", "staff");
          const fret = middleOf(layout, "open", "tab");
          expect(placeAt(staff, head.y)).toBe(preset.place);
          expect(stringAt(tab, fret.y)).toBe(preset.count);
          expect(noteAt(geometry, head.x, head.y)).toMatchObject({ note: "open", event: "bass", view: "staff" });
          expect(noteAt(geometry, fret.x, fret.y)).toMatchObject({ note: "open", event: "bass", view: "tab" });

          const emptyBeat = geometry.cells.find(
            ({ staff, measure, onset }) => staff === "electric" && measure === "m12" && onset === "1",
          );
          if (!emptyBeat) throw new Error("Missing the empty beat.");
          expect(noteAt(geometry, emptyBeat.x, head.y)).toBeNull();
          expect(meaningOf(layout, emptyBeat.x, head.y)).toEqual(["electric", "m12", preset.place]);

          // The first and last strings stay clickable on both staves and across system boundaries.
          const x = emptyBeat.x;
          const tabs = geometry.lines.filter(({ view, left, right }) => view === "tab" && left <= x && x < right);
          expect(tabs.length).toBeGreaterThanOrEqual(4);
          for (const lines of tabs) {
            expect(lines.count).toBe(preset.count);
            for (const string of [1, preset.count]) {
              for (const offset of [-0.49, 0, 0.49]) {
                const y = lines.top + (string - 1 + offset) * lines.gap;
                expect(meaningOf(layout, x, y)).toEqual([lines.staff, lines.measure, `string ${string}`]);
              }
            }
          }
        } finally {
          renderer.dispose();
        }
      },
    );
  });

  test.each([
    ["inside the staff", 120, 120, staff],
    ["inside the tab", 120, 230, tab],
    ["in the next bar", 300, 120, nextStaff],
    ["on the bar line, where the next bar begins", 250, 230, nextTab],
    ["above the staff, where ledger lines are", 120, 60, staff],
    ["between both, nearer to the staff", 120, 160, staff],
    ["between both, nearer to the tab", 120, 180, staff],
    ["in the next bar, nearer to the tab", 300, 180, nextStaff],
    ["at the end of the reach of the staff", 120, 190, staff],
    ["above the tab and out of the reach of the staff", 120, 191, tab],
    ["just below the tab", 120, 290, tab],
  ])("finds the lines %s", (_, x, y, lines) => {
    expect(linesAt(geometry, x, y)).toBe(lines);
  });

  test("gives the open low E of a guitar to the staff", () => {
    // Place -7 lies 35 below the staff, but only 25 above string 1.
    const lines = linesAt(geometry, 120, 175);
    expect(lines).toBe(staff);
    expect(placeAt(staff, 175)).toBe(-7);
  });

  test("leaves half a gap above string 1 to the tab", () => {
    // Here string 1 lies at 180, so its own room begins at 173.5.
    const close = { ...geometry, lines: [staff, { ...tab, top: 180 }] };
    expect([173, 174].map((y) => linesAt(close, 120, y)?.view)).toEqual(["staff", "tab"]);
  });

  test("divides the room between two systems in the middle", () => {
    // The tab ends at 265 and the staff of the next system begins at 320.
    const below: LinesBox = { ...staff, measure: "m3", top: 320 };
    const lines = [staff, tab, below, { ...tab, measure: "m3", top: 420 }];
    const found = [270, 292, 293, 319].map((y) => linesAt({ ...geometry, lines }, 120, y));
    expect(found).toEqual([tab, tab, below, below]);
  });

  test("counts the ledger lines of a system to its staff, in every bar", () => {
    // The tab ends at 265 and the staff of the next system begins at 420. The
    // head of a note in its first bar reaches up to 330.
    const below: LinesBox = { ...staff, measure: "m3", top: 420 };
    const beside: LinesBox = { ...below, measure: "m4", left: 250, right: 400 };
    const high: Geometry = {
      lines: [staff, tab, nextStaff, nextTab, below, beside],
      cells: [...geometry.cells, cell(0, 100, 250, { measure: "m3", event: "e3" })],
      notes: [...geometry.notes, { ...note("E7", "staff", 94, 330), event: "e3" }],
    };
    // The room between the tab and the head is divided in the middle.
    const found = [265, 297, 298, 335].flatMap((y) => [120, 300].map((x) => linesAt(high, x, y)));
    expect(found).toEqual([tab, nextTab, tab, nextTab, below, beside, below, beside]);
  });

  test("gives a low note the ledger room, but leaves string 1 to the tab", () => {
    // The head ends at 192, just above string 1 at 200. The room of the string begins at 193.5.
    const low = { ...geometry, cells: [cell(0, 100, 250, { event: "e1" })], notes: [note("C3", "staff", 94, 182)] };
    expect([191, 193, 194, 200].map((y) => linesAt(low, 200, y)?.view)).toEqual(["staff", "staff", "tab", "tab"]);
  });

  test.each([
    ["left of the first bar", 49, 120],
    ["right of the last bar", 400, 120],
    ["far above", 120, 49],
    ["far below", 120, 331],
  ])("finds nothing %s", (_, x, y) => {
    expect(linesAt(geometry, x, y)).toBeNull();
  });
});

/** The staff and the bar of a click, and its place or its string. */
function meaningOf({ geometry }: Layout, x: number, y: number) {
  const lines = linesAt(geometry, x, y);
  return lines && [lines.staff, lines.measure, placeAt(lines, y) ?? `string ${stringAt(lines, y)}`];
}

/** All cells of a staff in the system where a bar stands. */
function cellsBeside({ geometry }: Layout, { staff, view, top }: LinesBox): CellBox[] {
  const bars = geometry.lines.filter((lines) => lines.staff === staff && lines.view === view && lines.top === top);
  return geometry.cells.filter((cell) => cell.staff === staff && bars.some(({ measure }) => measure === cell.measure));
}

describe.each([0.75, 1, 1.25, 1.5625, 2, 2.5])("the height of a note far from its staff at scale %s", (scale) => {
  const renderer = createAlphaTabRenderer();
  afterAll(() => renderer.dispose());
  const quarter = value("quarter");

  /** Fret 22 of string 1 is a D7. Place 20 lies six spaces above the top line, which is place 8. */
  const withHighD = (bar: number) => {
    const tone = named("D7", "D7", { string: 1, fret: 22 });
    const high = [space("0", quarter), notes("high", "1", quarter, tone), space("2", quarter), space("3", quarter)];
    const bars = Array.from({ length: 12 }, (_, index) => (index === bar - 1 ? high : blank()));
    return renderer.layout({ score: guitar(...bars), width: 900, scale });
  };

  test.each([1, 12])("belongs to that staff in the whole system of bar %i", async (bar) => {
    const layout = await withHighD(bar);
    const lines = linesOf(layout, `m${bar}`, "staff");
    const { y } = middleOf(layout, "D7", "staff");
    for (const { x, measure } of cellsBeside(layout, lines)) {
      expect(meaningOf(layout, x, y)).toEqual(["guitar", measure, 20]);
      expect(meaningOf(layout, x, y + lines.gap / 2)).toEqual(["guitar", measure, 19]);
    }
  });

  test("leaves the last string above it to the system before", async () => {
    const layout = await withHighD(12);
    const { top, left, right } = linesOf(layout, "m12", "staff");
    const x = (left + right) / 2;
    const above = layout.geometry.lines.findLast(
      (lines) => lines.view === "tab" && lines.left <= x && x < lines.right && lines.top < top,
    );
    if (!above) throw new Error("there is no system before");
    for (const offset of [-0.49, 0, 0.49]) {
      const y = above.top + (above.count - 1 + offset) * above.gap;
      expect(meaningOf(layout, x, y)).toEqual(["guitar", above.measure, "string 6"]);
    }
  });

  test("belongs to its own hand of a piano", async () => {
    // Every note stands in a bar of its own. E4 lies on the bottom line of one staff, and G2 on that of the other.
    const tones = [
      ...[
        ["right", "B2", -10],
        ["right", "C3", -9],
        ["right", "F3", -6],
        ["right", "A3", -4],
      ],
      ...[
        ["left", "F4", 13],
        ["left", "A4", 15],
        ["left", "D5", 18],
      ],
      ...[
        ["right", "E6", 14],
        ["right", "G6", 16],
        ["right", "B6", 18],
      ],
      ...[
        ["left", "D1", -10],
        ["left", "F1", -8],
      ],
    ] as const;
    const barsOf = (hand: "right" | "left") =>
      tones.map(([own, written]) =>
        own === hand
          ? [
              [
                notes(`e${written}`, "0", quarter, named(written, written)),
                space("1", quarter),
                space("2", value("half")),
              ],
            ]
          : [blank()],
      );
    const score = scoreWindow({ kind: "pitched" }, [
      { name: "right", clef: "treble", key: 0, bars: barsOf("right") },
      { name: "left", clef: "bass", key: 0, bars: barsOf("left") },
    ]);
    const layout = await renderer.layout({ score, width: 900, scale });
    for (const [index, [hand, written, place]] of tones.entries()) {
      const { y } = middleOf(layout, written, "staff");
      for (const { x, measure } of cellsBeside(layout, linesOf(layout, `m${index + 1}`, "staff", hand))) {
        expect(meaningOf(layout, x, y), written).toEqual([hand, measure, place]);
      }
    }
  });
});

describe("noteAt", () => {
  test("finds each tone of a chord", () => {
    expect(noteAt(geometry, 100, 133)?.note).toBe("G4");
    expect(noteAt(geometry, 100, 117)?.note).toBe("B4");
  });

  test("takes the nearer tone where two heads overlap", () => {
    const overlapping = { ...geometry, notes: [note("low", "staff", 94, 124), note("high", "staff", 94, 116)] };
    expect(noteAt(overlapping, 100, 124.4)?.note).toBe("high");
    expect(noteAt(overlapping, 100, 125.6)?.note).toBe("low");
  });

  test("finds the same note in the tab", () => {
    expect(noteAt(geometry, 100, 226)).toEqual(note("G4", "tab", 94, 221));
  });

  test("takes the nearer number between those of one beat on one string", () => {
    // Two numbers of e1 and one of e2 on string 2, and one of e1 on string 3.
    const number = (name: string, event: string, x: number, y = 208): NoteBox => ({
      ...note(name, "tab", x, y),
      event,
    });
    const notes = [
      number("5", "e1", 80, 208),
      number("0", "e1", 100),
      number("7", "e2", 130),
      number("2", "e1", 90, 221),
    ];
    const cells = [cell(0, 96, 136, { event: "e1" }), cell(1, 136, 250, { event: "e2" })];
    const shared = { ...geometry, cells, notes };
    // The numbers end at 92 and 112, so the middle of the first gap is 96. There the right one is meant.
    expect([92, 95, 96, 97, 100].map((x) => noteAt(shared, x, 213)?.note)).toEqual(["5", "5", "0", "0", "0"]);
    // Between two beats and beside the row there is no number.
    expect([79, 113, 121, 129, 143].map((x) => noteAt(shared, x, 213))).toEqual([null, null, null, null, null]);
    // The other string has one number, and nothing lies between two strings.
    expect(noteAt(shared, 88, 226)).toBeNull();
    expect(noteAt(shared, 96, 219.5)).toBeNull();
    // String 2 begins at 206.5, but its numbers at 208 and end at 218.
    expect([207, 208, 218, 219].map((y) => noteAt(shared, 95, y)?.note)).toEqual([undefined, "5", "5", undefined]);
  });

  test("looks for two such numbers only in the bar and on the staff under the point", () => {
    // A renderer may list the notes in any order. A head at the height of a string is no number.
    const signs = [note("right", "tab", 100, 208), note("left", "tab", 80, 208), note("head", "staff", 120, 208)];
    const notes = signs.map((sign) => ({ ...sign, event: "e9" }));
    const nameAt = (x: number, ...cells: CellBox[]) => noteAt({ ...geometry, cells, notes }, x, 213)?.note;
    const own = cell(1, 96, 250, { event: "e9" });
    expect([95, 97, 116].map((x) => nameAt(x, own))).toEqual(["left", "right", undefined]);
    expect(nameAt(97, { ...own, voice: 2 })).toBe("right");
    // Bar m1 of staff g has a beat of its own here.
    const here = cell(0, 60, 96, { event: "e1" });
    expect(nameAt(97, here, { ...own, measure: "m2" })).toBeUndefined();
    expect(nameAt(97, here, { ...own, staff: "other" })).toBeUndefined();
    expect(nameAt(97, here)).toBeUndefined();
  });

  test("finds nothing beside a head", () => {
    expect(noteAt(geometry, 93, 130)).toBeNull();
    expect(noteAt(geometry, 107, 130)).toBeNull();
    expect(noteAt(geometry, 100, 136)).toBeNull();
  });
});

/** Written pitches of a guitar by string and fret. */
const WRITTEN = {
  ...{ "1/12": "E6", "1/7": "B5", "2/12": "B5", "2/7": "F#5", "2/0": "B4" },
  ...{ "3/12": "G5", "3/7": "D5", "3/0": "G4", "4/12": "D5", "4/7": "A4", "6/12": "E4", "6/7": "B3" },
} as const;
type Fret = keyof typeof WRITTEN;

/** A quarter with these frets, which also name its notes. */
const chord = (event: string, onset: string, ...frets: readonly Fret[]) => {
  const tones = frets.map((name) => {
    const [string = 0, fret = 0] = name.split("/").map(Number);
    return named(`${event} ${name}`, WRITTEN[name], { string, fret });
  });
  return notes(event, onset, value("quarter"), ...tones);
};

/** The box of a number, and its middle height. */
const numberOf = ({ geometry }: Layout, name: string) => {
  const box = geometry.notes.find(({ note, view }) => note === name && view === "tab")?.box;
  if (!box) throw new Error(`${name} has no number.`);
  return { left: box.x, right: box.x + box.width, top: box.y, bottom: box.y + box.height, y: box.y + box.height / 2 };
};

describe.each([0.75, 1, 1.25, 1.5625, 2, 2.5])("the gap between two numbers on one string at scale %s", (scale) => {
  const renderer = createAlphaTabRenderer();
  afterAll(() => renderer.dispose());

  // A single number of the next string covers the half of the gap beside the 12. The half beside the 7 lies free.
  test.each([
    { row: ["2/12", "2/7"], single: "3/0", covered: 0.4, free: 0.6 },
    { row: ["2/7", "2/12"], single: "3/0", covered: 0.6, free: 0.4 },
    { row: ["3/12", "3/7"], single: "2/0", covered: 0.4, free: 0.6 },
    { row: ["3/7", "3/12"], single: "2/0", covered: 0.6, free: 0.4 },
  ] as const)(
    "belongs to $row.0 and $row.1, although $single reaches up to it",
    async ({ row, single, covered, free }) => {
      const bar = [chord("e", "0", ...row, single), ...blank().slice(1)];
      const layout = await renderer.layout({ score: guitar(bar), width: 900, scale });
      const { geometry } = layout;
      const tab = linesOf(layout, "m1", "tab");
      const [first, last, other] = [
        numberOf(layout, `e ${row[0]}`),
        numberOf(layout, `e ${row[1]}`),
        numberOf(layout, `e ${single}`),
      ];
      // How far a point lies on the way from one number of the row to the other, and from its string to the next one.
      const xAt = (share: number) => first.right + share * (last.left - first.right);
      const yAt = (share: number) => first.y + share * (other.y - first.y);
      const nameAt = (x: number, y: number) => noteAt(geometry, xAt(x), yAt(y))?.note;
      const coveringAt = (x: number, y: number) =>
        geometry.notes
          .filter(({ box }) => xAt(x) >= box.x && xAt(x) <= box.x + box.width)
          .filter(({ box }) => yAt(y) >= box.y && yAt(y) <= box.y + box.height)
          .map(({ note }) => note);
      expect(last.left - first.right).toBeGreaterThan(4 * scale);

      // Just before half of the way the string of the row is still the nearer one, but both strings have numbers there.
      const [near, beyond] = [0.48, 0.52];
      expect([near, beyond].map((y) => linesAt(geometry, xAt(free), yAt(y)))).toEqual([tab, tab]);
      expect([near, beyond].map((y) => `${stringAt(tab, yAt(y))}`)).toEqual([row[0][0], single[0]]);
      for (const { top, bottom } of [first, last, other]) {
        expect([near, beyond].map((y) => yAt(y) > top && yAt(y) < bottom)).toEqual([true, true]);
      }
      expect([near, beyond].map((y) => coveringAt(free, y))).toEqual([[], []]);
      const seven = row.find((name) => name.endsWith("/7"));
      expect(nameAt(free, near)).toBe(`e ${seven}`);
      // The next string has only one number, so nothing lies between two of them.
      expect(nameAt(free, beyond)).toBeUndefined();

      // A number means itself wherever it reaches.
      expect(coveringAt(covered, near)).toEqual([`e ${single}`]);
      expect(nameAt(covered, near)).toBe(`e ${single}`);
      expect(noteAt(geometry, (other.left + other.right) / 2, other.y)?.note).toBe(`e ${single}`);
      // In the middle of the string nothing covers the gap, and the row ends with its numbers.
      expect([0.1, 0.4, 0.6, 0.9].map((x) => nameAt(x, 0))).toEqual([0, 0, 1, 1].map((index) => `e ${row[index]}`));
      expect([first.left - scale, last.right + scale].map((x) => noteAt(geometry, x, first.y))).toEqual([null, null]);
    },
  );

  // Beyond the outer strings there is no other string, and a number reaches a little farther than half of the way.
  test.each([
    { count: 6, row: ["1/12", "1/7"], heights: [-0.53, -0.48, 0, 0.48], next: 0.52, string: 2 },
    { count: 6, row: ["6/12", "6/7"], heights: [0.53, 0.48, 0, -0.48], next: -0.52, string: 5 },
    { count: 4, row: ["4/12", "4/7"], heights: [0.53, 0.48, 0, -0.48], next: -0.52, string: 3 },
  ] as const)(
    "reaches as far as $row.0 and $row.1 of $count strings",
    async ({ count, row, heights, next, string }) => {
      const instrument = { ...GUITAR, strings: GUITAR.strings.slice(0, count) };
      const bar = [chord("e", "0", ...row), ...blank().slice(1)];
      const score = scoreWindow(instrument, [{ name: "guitar", clef: "trebleOctaveDown", key: 1, bars: [[bar]] }]);
      const layout = await renderer.layout({ score, width: 900, scale });
      const { geometry } = layout;
      const tab = linesOf(layout, "m1", "tab");
      const [first, last] = [numberOf(layout, `e ${row[0]}`), numberOf(layout, `e ${row[1]}`)];
      const namesAt = (height: number) =>
        [0.25, 0.75].map((share) => {
          const x = first.right + share * (last.left - first.right);
          return noteAt(geometry, x, first.y + height * tab.gap)?.note;
        });
      for (const height of heights) expect(namesAt(height), `${height}`).toEqual(row.map((name) => `e ${name}`));
      expect(stringAt(tab, first.y + heights[0] * tab.gap)).toBeNull();
      // The other side ends at the room of the next string, and nothing reaches beyond the numbers.
      expect(stringAt(tab, first.y + next * tab.gap)).toBe(string);
      expect([next, heights[0] + Math.sign(heights[0]) * 0.02].flatMap(namesAt)).toEqual(Array(4).fill(undefined));
    },
  );

  test("ends with its beat", async () => {
    const bar = [chord("one", "0", "2/12", "2/7"), chord("two", "1", "2/12", "2/7"), ...blank().slice(2)];
    const layout = await renderer.layout({ score: guitar(bar), width: 900, scale });
    const { geometry } = layout;
    const played = geometry.cells.filter(({ event }) => event !== null).map(({ event, measure }) => [event, measure]);
    expect(played).toEqual([
      ["one", "m1"],
      ["two", "m1"],
    ]);
    const [last, next] = [numberOf(layout, "one 2/7"), numberOf(layout, "two 2/12")];
    expect([last.y, next.y].map((y) => stringAt(linesOf(layout, "m1", "tab"), y))).toEqual([2, 2]);
    for (const share of [0.1, 0.5, 0.9]) {
      expect(noteAt(geometry, last.right + share * (next.left - last.right), last.y)).toBeNull();
    }
  });

  test("means nothing on another staff or in another system", async () => {
    // Two guitars of twelve bars. Only the second one plays, and only in the last bar.
    const empty = Array.from({ length: 12 }, () => [blank()]);
    const played = [[chord("e", "0", "2/12", "2/7"), ...blank().slice(1)]];
    const staves = [
      { name: "first", bars: empty },
      { name: "second", bars: [...empty.slice(1), played] },
    ].map((staff) => ({ ...staff, clef: "trebleOctaveDown" as const, key: 1 }));
    const layout = await renderer.layout({ score: scoreWindow(GUITAR, staves), width: 900, scale });
    const { geometry } = layout;
    const [first, last] = [numberOf(layout, "e 2/12"), numberOf(layout, "e 2/7")];
    const x = first.right + 0.75 * (last.left - first.right);
    // String 2 of every tab above this gap, and its own.
    const found = geometry.lines
      .filter(({ view, left, right }) => view === "tab" && left <= x && x < right)
      .map((tab) => ({ staff: tab.staff, measure: tab.measure, note: noteAt(geometry, x, tab.top + tab.gap)?.note }));
    expect(found.filter(({ note }) => note)).toEqual([{ staff: "second", measure: "m12", note: "e 2/7" }]);
    // Both guitars of the last system and of at least one before it.
    expect(found.length).toBeGreaterThanOrEqual(4);
    expect(found.filter(({ measure }) => measure === "m12").map(({ staff }) => staff)).toEqual(["first", "second"]);
  });
});

describe("stringAt", () => {
  test("counts the strings from the top line", () => {
    expect([200, 213, 226, 239, 252, 265].map((y) => stringAt(tab, y))).toEqual([1, 2, 3, 4, 5, 6]);
  });

  test("takes the nearest line and nothing beyond the outer ones", () => {
    expect([194, 206, 207, 271].map((y) => stringAt(tab, y))).toEqual([1, 1, 2, 6]);
    expect([193, 272].map((y) => stringAt(tab, y))).toEqual([null, null]);
  });

  test("knows no string on a staff", () => {
    expect(stringAt(staff, 100)).toBeNull();
  });
});

describe("placeAt", () => {
  test("counts lines and spaces up from the bottom line", () => {
    expect([140, 135, 130, 120, 100].map((y) => placeAt(staff, y))).toEqual([0, 1, 2, 4, 8]);
  });

  test("goes on where the ledger lines are", () => {
    expect([145, 150, 95, 80].map((y) => placeAt(staff, y))).toEqual([-1, -2, 9, 12]);
  });

  test("takes the nearest place", () => {
    expect([142, 143, 137].map((y) => placeAt(staff, y))).toEqual([0, -1, 1]);
  });

  test("knows no place on a tab", () => {
    expect(placeAt(tab, 200)).toBeNull();
  });
});

describe("cellAt", () => {
  const indexAt = (x: number, voice = 1, measure = "m1") => cellAt(geometry, "g", voice, measure, x)?.index;

  test.each([
    { fret: 0, written: "E5", width: 641 },
    { fret: 0, written: "E5", width: 656 },
    { fret: 12, written: "E6", width: 641 },
    { fret: 12, written: "E6", width: 656 },
  ])("keeps the gaps between 32nds at fret $fret clickable at large zoom and width $width", async (bar) => {
    const score = guitar(alternating(bar), ...Array.from({ length: 7 }, blank));
    const renderer = createAlphaTabRenderer();
    try {
      const layout = await renderer.layout({ score, width: bar.width, scale: 2.5 });
      const { geometry } = layout;
      const tab = linesOf(layout, "m1", "tab");
      const empty = geometry.cells.filter(({ measure, event }) => measure === "m1" && event === null);
      expect(empty.map(({ onset }) => onset)).toEqual(Array.from({ length: 16 }, (_, k) => `${2 * k + 1}/8`));
      for (const string of [1, 3]) {
        const y = tab.top + (string - 1) * tab.gap;
        for (const cell of empty) {
          for (const x of [cell.x, cell.x + 0.4 * (cell.end - cell.x)]) {
            expect(noteAt(geometry, x, y), `string ${string} at ${cell.onset}`).toBeNull();
            expect(cellAt(geometry, cell.staff, cell.voice, cell.measure, x)).toBe(cell);
          }
        }
      }
    } finally {
      renderer.dispose();
    }
  });

  test("gives each cell the room up to the next head", () => {
    expect([100, 143, 145, 150, 193, 195, 249].map((x) => indexAt(x))).toEqual([0, 0, 1, 1, 1, 2, 2]);
  });

  test("gives the room before the first note to the first cell", () => {
    expect(indexAt(50)).toBe(0);
  });

  test("looks only at the voice and the bar it is asked for", () => {
    expect(cellAt(geometry, "g", 2, "m1", 200)?.onset).toBe("1/2");
    expect(cellAt(geometry, "g", 1, "m2", 300)?.measure).toBe("m2");
  });

  test.each([
    ["left of the bar", "g", 1, "m1", 49],
    ["at its right end", "g", 1, "m1", 250],
    ["in a voice that is not there", "g", 3, "m1", 100],
    ["in a bar that is not there", "g", 1, "m9", 100],
    ["on a staff that is not there", "other", 1, "m1", 100],
  ])("finds nothing %s", (_, name, voice, measure, x) => {
    expect(cellAt(geometry, name, voice, measure, x)).toBeNull();
  });
});

describe("roomOf", () => {
  const roomIn = (cells: readonly CellBox[], notes: readonly NoteBox[] = []) => {
    const [first] = cells;
    if (!first) throw new Error("There is no cell.");
    return roomOf({ ...geometry, cells, notes }, first);
  };
  const wide: NoteBox = { note: "E6", event: "e2", view: "tab", box: { x: 185, y: 194, width: 30, height: 12 } };

  test("ends at the bar line, or where the next cell begins", () => {
    expect(roomIn([cell(1, 150, 250)])).toBe(100);
    expect(roomIn([cell(1, 150, 200), cell(2, 200, 250)])).toBe(44);
    // Another voice, bar or staff does not count.
    const others = [{ voice: 2 }, { measure: "m2" }, { staff: "other" }].map((other) => cell(2, 200, 250, other));
    expect(roomIn([cell(1, 150, 250), ...others])).toBe(100);
  });

  test("ends before a number that is wider than a head", () => {
    expect(roomIn([cell(1, 150, 200), cell(2, 200, 250, { event: "e2" })], [wide])).toBe(35);
    expect(roomIn([cell(1, 150, 200), cell(2, 200, 250, { event: "e3" })], [wide])).toBe(44);
  });

  test("ends before a head that stands to the left of its beat", () => {
    // Two neighboring tones have no room on the same side of their stem.
    const left: NoteBox = { note: "F5", event: "e2", view: "staff", box: { x: 183, y: 100, width: 12, height: 10 } };
    expect(roomIn([cell(1, 150, 200), cell(2, 200, 250, { event: "e2" })], [left])).toBe(33);
  });

  test("is half of the way in a crowded bar, and never less than nothing", () => {
    expect(roomIn([cell(1, 150, 158), cell(2, 158, 250)])).toBe(4);
    expect(roomIn([cell(1, 190, 200), cell(2, 200, 250, { event: "e2" })], [wide])).toBe(0);
  });

  test.each([0.75, 1.25, 2.5])("keeps every place before fret 12 clickable at scale %s", async (scale) => {
    const renderer = createAlphaTabRenderer();
    const quarter = value("quarter");
    const high = (name: string, onset: string) =>
      notes(name, onset, quarter, named(name, "E6", { string: 1, fret: 12 }));
    const barOf = (index: number) => [
      space("0", quarter),
      high(`a${index}`, "1"),
      space("2", quarter),
      high(`b${index}`, "3"),
    ];
    try {
      for (const width of [300 * scale, 1000 * scale]) {
        const { geometry } = await renderer.layout({ score: guitar(barOf(1), barOf(2), barOf(3)), width, scale });
        const empty = geometry.cells.filter(({ event }) => event === null);
        expect(empty).toHaveLength(6);
        for (const cell of empty) {
          const next = geometry.cells.find(
            ({ measure, index }) => measure === cell.measure && index === cell.index + 1,
          );
          const signs = geometry.notes.filter(({ event }) => event === next?.event);
          expect(signs.map(({ view }) => view)).toEqual(["staff", "tab"]);
          // With a step of a 32nd an empty beat has eight places.
          for (const within of [0, 1, 2, 3, 4, 5, 6, 7].map((place) => place / 8)) {
            const x = cell.x + within * roomOf(geometry, cell);
            const where = `${within} of ${cell.onset} in ${cell.measure}`;
            for (const { box } of signs) expect(noteAt(geometry, x, box.y + box.height / 2), where).toBeNull();
            expect(cellAt(geometry, cell.staff, cell.voice, cell.measure, x), where).toBe(cell);
          }
        }
      }
    } finally {
      renderer.dispose();
    }
  });
});
