import { describe, expect, test } from "vitest";
import type { CellBox, Geometry, LinesBox, NoteBox } from "../src/contract.ts";
import { cellAt, createAlphaTabRenderer, linesAt, noteAt, placeAt, stringAt } from "../src/index.ts";
import { linesOf } from "./drawing.ts";
import { alternating, blank, guitar } from "./scores.ts";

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
    cell(0, 100, 150),
    cell(1, 150, 200),
    cell(2, 200, 250),
    cell(0, 120, 250, { voice: 2, onset: "1/2" }),
    cell(0, 260, 400, { measure: "m2" }),
  ],
  notes: [note("G4", "staff", 94, 125), note("B4", "staff", 94, 115), note("G4", "tab", 94, 221)],
};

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

  test.each([
    ["left of the first bar", 49, 120],
    ["right of the last bar", 400, 120],
    ["far above", 120, 49],
    ["far below", 120, 331],
  ])("finds nothing %s", (_, x, y) => {
    expect(linesAt(geometry, x, y)).toBeNull();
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
    const shared = { ...geometry, notes };
    // The numbers end at 92 and 112, so the middle of the first gap is 96.
    expect([92, 95, 97, 100].map((x) => noteAt(shared, x, 213)?.note)).toEqual(["5", "5", "0", "0"]);
    // Between two beats and beside the row there is no number.
    expect([79, 113, 121, 129, 143].map((x) => noteAt(shared, x, 213))).toEqual([null, null, null, null, null]);
    // The other string has one number, and nothing lies between two strings.
    expect(noteAt(shared, 88, 226)).toBeNull();
    expect(noteAt(shared, 96, 219.5)).toBeNull();
  });

  test("finds nothing beside a head", () => {
    expect(noteAt(geometry, 93, 130)).toBeNull();
    expect(noteAt(geometry, 107, 130)).toBeNull();
    expect(noteAt(geometry, 100, 136)).toBeNull();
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
