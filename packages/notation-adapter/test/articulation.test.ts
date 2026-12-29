import { model, Settings } from "@coderline/alphatab/core";
import { expect, test, vi } from "vitest";
import type { FrettedArticulation, Layout, NoteView, ScoreWindow, View } from "../src/index.ts";
import { createAlphaTabRenderer, noteAt } from "../src/index.ts";
import { buildDrawing } from "../src/model.ts";
import { linesOf, middleOf, signsOf, textsOf } from "./drawing.ts";
import { GUITAR, guitar, note, notes, rest, scoreWindow, space, value } from "./scores.ts";

const open = note("open", "E5", { string: 1, fret: 0 });
const octave = note("octave", "E6", { string: 1, fret: 12 });
const dead = (tone: NoteView) => ({ ...tone, articulation: "dead" as const });
const deadHead = 0xe0aa;
const quarter = value("quarter");
const restOfBar = [rest("rest", "1", quarter), space("2", value("half"))];

async function render(score: ScoreWindow, scale = 1.25) {
  const renderer = createAlphaTabRenderer();
  try {
    return await renderer.layout({ score, width: 760, scale });
  } finally {
    renderer.dispose();
  }
}

const draw = (chord: readonly NoteView[], scale?: number) =>
  render(guitar([notes("chord", "0", value("whole"), ...chord)]), scale);

function boxOf({ geometry }: Layout, name: string, view: View) {
  const found = geometry.notes.find((box) => box.note === name && box.view === view);
  if (!found) throw new Error(`No ${view} box for ${name}.`);
  return found.box;
}

function expectLinked(layout: Layout, note: string, event: string) {
  for (const view of ["staff", "tab"] as const) {
    const box = boxOf(layout, note, view);
    expect(box.width, `${note} on the ${view}`).toBeGreaterThan(0);
    expect(box.height, `${note} on the ${view}`).toBeGreaterThan(0);
    const { x, y } = middleOf(layout, note, view);
    expect(noteAt(layout.geometry, x, y)).toEqual({ note, event, view, box });
  }
}

/** Match what the SVG paints at this label's anchor, independently of renderer note values. */
function tabLabels(layout: Layout, name: string) {
  const box = boxOf(layout, name, "tab");
  return textsOf(layout)
    .filter(({ text, x, y }) => {
      const anchor = text === "x" ? box.x + box.width / 2 : box.x;
      return Math.abs(x - anchor) < 0.01 && y >= box.y && y <= box.y + box.height;
    })
    .map(({ text }) => text);
}

test("one dead note has an X head, an x label and positive geometry", async () => {
  const layout = await draw([dead(open)]);
  expect(signsOf(layout).filter(({ code }) => code === deadHead)).toHaveLength(1);
  expect(tabLabels(layout, open.note)).toEqual(["x"]);
  expectLinked(layout, open.note, "chord");
});

test("both x labels on a shared string identify their own tones", async () => {
  const layout = await draw([dead(open), dead(octave)]);
  for (const tone of [open, octave]) {
    const { x, y } = middleOf(layout, tone.note, "tab");
    expect(noteAt(layout.geometry, x, y)?.note).toBe(tone.note);
  }
});

test("both x labels on a shared string have measured widths", async () => {
  const layout = await draw([dead(open), dead(octave)]);
  for (const tone of [open, octave]) {
    expect(boxOf(layout, tone.note, "tab").width).toBeGreaterThan(0);
  }
});

test.each([
  [1, 15],
  [2, 29],
])("reserves the browser ink width for an x at scale %s while leaving numbers alone", async (scale, width) => {
  const plain = await draw([octave], scale);
  const shared = dead({ ...open, note: "shared" });
  const score = guitar([
    notes("single", "0", quarter, dead(open)),
    notes("row", "1", quarter, shared, octave),
    space("2", value("half")),
  ]);
  const context = {
    font: "",
    textAlign: "left",
    measureText: vi.fn(() => ({ actualBoundingBoxLeft: 3 * scale, actualBoundingBoxRight: 7 * scale })),
  };
  vi.stubGlobal("document", { createElement: () => ({ getContext: () => context }) });
  try {
    const layout = await render(score, scale);
    expect(context.font).toContain(`${14 * scale}px`);
    expect(context.textAlign).toBe("center");
    expect(context.measureText.mock.calls).toEqual([["x"]]);
    for (const [name, event] of [
      [open.note, "single"],
      [shared.note, "row"],
    ] as const) {
      expect(boxOf(layout, name, "tab").width).toBeCloseTo(width);
      expect(tabLabels(layout, name)).toEqual(["x"]);
      expectLinked(layout, name, event);
    }
    const anchored = layout.pieces.flatMap(({ svg }) => [...svg.matchAll(/text-anchor="middle">x<\/text>/g)]);
    expect(anchored).toHaveLength(2);
    expect(boxOf(layout, octave.note, "tab").width).toBeCloseTo(boxOf(plain, octave.note, "tab").width);
    expect(tabLabels(layout, octave.note)).toEqual(["12"]);
    expectLinked(layout, octave.note, "row");
  } finally {
    vi.unstubAllGlobals();
  }
});

test("a dead tone in an ordinary chord leaves its sibling and the following rest plain", async () => {
  const sibling = note("sibling", "B4", { string: 2, fret: 0 });
  const score = guitar([notes("chord", "0", quarter, dead(octave), sibling), ...restOfBar]);
  const layout = await render(score);

  const heads = signsOf(layout).filter(({ code }) => code === deadHead || code === 0xe0a4);
  expect(heads.map(({ code }) => code).sort()).toEqual([0xe0a4, deadHead]);
  for (const [name, code, label] of [
    [octave.note, deadHead, "x"],
    [sibling.note, 0xe0a4, "0"],
  ] as const) {
    expectLinked(layout, name, "chord");
    const box = boxOf(layout, name, "staff");
    expect(heads.find((head) => head.code === code)?.y).toBeCloseTo(box.y + box.height / 2, 0);
    expect(tabLabels(layout, name)).toEqual([label]);
  }
  expect(signsOf(layout).filter(({ code }) => code === 0xe4e5)).toHaveLength(1);
  expect(layout.geometry.notes.map(({ event }) => event)).toEqual(Array(4).fill("chord"));
});

test.each([0.75, 1.25, 2.5])(
  "keeps x/x, cleared x/12 and their neighboring gaps clickable at scale %s",
  async (scale) => {
    const first = dead(open);
    const last = dead(octave);
    const next = note("next", "B5", { string: 1, fret: 7 });
    const score = (second: NoteView) =>
      guitar([
        notes("chord", "0", quarter, first, second),
        notes("next", "1", quarter, next),
        space("2", value("half")),
      ]);

    for (const [second, lastLabel] of [
      [last, "x"],
      [octave, "12"],
    ] as const) {
      const layout = await render(score(second), scale);
      expect(tabLabels(layout, first.note)).toEqual(["x"]);
      expect(tabLabels(layout, second.note)).toEqual([lastLabel]);
      expect(tabLabels(layout, next.note)).toEqual(["7"]);
      expect(signsOf(layout).filter(({ code }) => code === deadHead)).toHaveLength(lastLabel === "x" ? 2 : 1);
      expectLinked(layout, first.note, "chord");
      expectLinked(layout, second.note, "chord");
      expectLinked(layout, next.note, "next");

      const [left, right, after] = [first, second, next].map(({ note }) => boxOf(layout, note, "tab"));
      if (!left || !right || !after) throw new Error("Missing TAB boxes.");
      const y = left.y + left.height / 2;
      const inRow = right.x - (left.x + left.width);
      const betweenBeats = after.x - (right.x + right.width);
      expect(right.width / left.width).toBeCloseTo(lastLabel === "x" ? 1 : 2);
      expect(inRow).toBeGreaterThan(0);
      expect(betweenBeats).toBeGreaterThan(inRow);
      expect(noteAt(layout.geometry, left.x + left.width + inRow * 0.25, y)?.note).toBe(first.note);
      expect(noteAt(layout.geometry, left.x + left.width + inRow * 0.75, y)?.note).toBe(second.note);
      expect(noteAt(layout.geometry, right.x + right.width + betweenBeats / 2, y)).toBeNull();
      expect(noteAt(layout.geometry, left.x + left.width / 2, y + linesOf(layout, "m1", "tab").gap)).toBeNull();
    }
    expect(last.stop).toEqual({ string: 1, fret: 12 });
    expect(last.written).toEqual({ step: "E", alteration: 0, octave: 6 });
    expect(last.articulation).toBe("dead");
  },
);

test("two voices with adjacent pitches keep individual heads and shared-row labels", async () => {
  const up = dead(note("up", "C5", { string: 2, fret: 1 }));
  const down = dead(note("down", "B4", { string: 2, fret: 0 }));
  const score = scoreWindow(GUITAR, [
    {
      name: "guitar",
      clef: "trebleOctaveDown",
      key: 1,
      bars: [[[notes("upper", "0", quarter, up), ...restOfBar], [notes("lower", "0", value("whole"), down)]]],
    },
  ]);
  const layout = await render(score);
  for (const [tone, event] of [
    [up, "upper"],
    [down, "lower"],
  ] as const) {
    expectLinked(layout, tone.note, event);
    expect(tabLabels(layout, tone.note)).toEqual(["x"]);
  }
  const heads = signsOf(layout).filter(({ code }) => code === deadHead);
  expect(heads).toHaveLength(2);
  expect(heads.map(({ x }) => x).sort()).toEqual([up, down].map(({ note }) => boxOf(layout, note, "staff").x).sort());
});

const accents = [
  ["staccato", true, model.AccentuationType.None, [0xe4a2, 0xe4a3]],
  ["accent", false, model.AccentuationType.Normal, [0xe4a0, 0xe4a1]],
  ["heavyAccent", false, model.AccentuationType.Heavy, [0xe4ac, 0xe4ad]],
  ["tenuto", false, model.AccentuationType.Tenuto, [0xe4a4, 0xe4a5]],
] as const satisfies readonly (readonly [FrettedArticulation, boolean, model.AccentuationType, readonly number[]])[];
const accentCodes: readonly number[] = accents.flatMap(([, , , codes]) => codes);

test.each(accents)(
  "%s stays on its tones, groups on the staff and keeps each linked fret",
  async (kind, staccato, accent, codes) => {
    const first = { ...octave, articulation: kind };
    const sibling = note("sibling", "B4", { string: 2, fret: 0 });
    const second = { ...note("second", "G4", { string: 3, fret: 0 }), articulation: kind };
    const score = guitar([notes("chord", "0", quarter, first, sibling, second), ...restOfBar]);
    const { notes: notation } = buildDrawing(score, new Settings());
    expect(
      [...notation].map(([tone, { view }]) => [view.note, tone.isDead, tone.isStaccato, tone.accentuated, tone.fret]),
    ).toEqual([
      [first.note, false, staccato, accent, 12],
      [sibling.note, false, false, model.AccentuationType.None, 0],
      [second.note, false, staccato, accent, 0],
    ]);

    const layout = await render(score);
    const marks = signsOf(layout).filter(({ code }) => accentCodes.includes(code));
    expect(marks).toHaveLength(1);
    expect(codes).toContain(marks[0]?.code);
    expect(marks[0]?.y).toBeLessThan(linesOf(layout, "m1", "tab").top);
    for (const [tone, label] of [
      [first, "12"],
      [sibling, "0"],
      [second, "0"],
    ] as const) {
      expectLinked(layout, tone.note, "chord");
      expect(tabLabels(layout, tone.note)).toEqual([label]);
    }

    const plain = await render(guitar([notes("chord", "0", quarter, octave, sibling), ...restOfBar]));
    expect(signsOf(plain).filter(({ code }) => accentCodes.includes(code))).toEqual([]);
  },
);

test("staff articulations coexist with Palm mute and Let ring on distinct tones", async () => {
  const accent = { ...octave, articulation: "accent" as const };
  const muted = { ...note("muted", "B4", { string: 2, fret: 0 }), palmMute: true };
  const ring = { ...note("ring", "G4", { string: 3, fret: 0 }), letRing: true };
  const tenuto = { ...note("tenuto", "D4", { string: 4, fret: 0 }), articulation: "tenuto" as const };
  const layout = await render(guitar([notes("chord", "0", quarter, accent, muted, ring, tenuto), ...restOfBar]));

  const marks = signsOf(layout).filter(({ code }) => accentCodes.includes(code));
  expect(marks.map(({ code }) => code & ~1).sort()).toEqual([0xe4a0, 0xe4a4]);
  const techniques = textsOf(layout).filter(({ text }) => text === "LetRing" || text === "P.M.");
  expect(techniques.map(({ text }) => text).sort()).toEqual(["LetRing", "P.M."]);
  for (const [tone, label] of [
    [accent, "12"],
    [muted, "0"],
    [ring, "0"],
    [tenuto, "0"],
  ] as const) {
    expectLinked(layout, tone.note, "chord");
    expect(tabLabels(layout, tone.note)).toEqual([label]);
  }
});

test("vibrato builds note effects for both strengths and leaves the adjacent chord tone and beat plain", async () => {
  const slight = { ...open, vibrato: "slight" as const };
  const wide = { ...note("wide", "C5", { string: 2, fret: 1 }), vibrato: "wide" as const };
  const plain = note("plain", "A4", { string: 3, fret: 2 });
  const score = guitar([notes("chord", "0", quarter, slight, wide, plain), ...restOfBar]);
  const { notes: notation } = buildDrawing(score, new Settings());
  expect([...notation].map(([tone, { view }]) => [view.note, tone.vibrato, tone.beat.vibrato])).toEqual([
    [slight.note, model.VibratoType.Slight, model.VibratoType.None],
    [wide.note, model.VibratoType.Wide, model.VibratoType.None],
    [plain.note, model.VibratoType.None, model.VibratoType.None],
  ]);
  const layout = await render(score);
  for (const [tone, label] of [
    [slight, "0"],
    [wide, "1"],
    [plain, "2"],
  ] as const) {
    expectLinked(layout, tone.note, "chord");
    expect(tabLabels(layout, tone.note)).toEqual([label]);
  }
});

test.each([
  ["slight", model.VibratoType.Slight, 0xeaba],
  ["wide", model.VibratoType.Wide, 0xeabb],
] as const)("%s tremolo-bar vibrato builds one beat effect independently of each tone", async (width, type, glyph) => {
  const upper = { ...open, vibrato: "wide" as const };
  const lower = { ...note("lower", "C5", { string: 2, fret: 1 }), vibrato: "slight" as const };
  const sibling = note("sibling", "G4", { string: 3, fret: 0 });
  const later = { ...open, note: "later" };
  const chord = { ...notes("chord", "0", quarter, upper, lower, sibling), tremoloBarVibrato: width };
  const score = guitar([chord, notes("next", "1", quarter, later), space("2", value("half"))]);
  const { notes: notation } = buildDrawing(score, new Settings());
  expect([...notation].map(([tone, { view }]) => [view.note, tone.vibrato, tone.beat.vibrato])).toEqual([
    [upper.note, model.VibratoType.Wide, type],
    [lower.note, model.VibratoType.Slight, type],
    [sibling.note, model.VibratoType.None, type],
    [later.note, model.VibratoType.None, model.VibratoType.None],
  ]);
  const layout = await render(score);
  const signs = signsOf(layout);
  const tab = linesOf(layout, "m1", "tab");
  const staff = linesOf(layout, "m1", "staff");
  for (const code of [glyph, 0xeab2, 0xeab3]) {
    const ink = signs.filter((sign) => sign.code === code);
    expect(ink).toHaveLength(2);
    expect(ink.some(({ y }) => y < staff.top)).toBe(true);
    expect(ink.some(({ y }) => y > staff.top && y < tab.top)).toBe(true);
  }
  for (const tone of [upper, lower, sibling]) expectLinked(layout, tone.note, "chord");
  expectLinked(layout, later.note, "next");
});
