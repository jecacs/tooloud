import { expect, test } from "vitest";
import {
  createAlphaTabRenderer,
  hasValidStandardBassClaim,
  type Instrument,
  isStandardBass,
  linesAt,
  placeAt,
  type ScoreWindow,
} from "../src/index.ts";
import { linesOf, SIGN, textsOf } from "./drawing.ts";
import { blank, note, notes, pitch, scoreWindow, value } from "./scores.ts";

const setup = {
  kind: "fretted",
  strings: [
    { string: 1, open: pitch("G2"), midi: 43 },
    { string: 2, open: pitch("D2"), midi: 38 },
    { string: 3, open: pitch("A1"), midi: 33 },
    { string: 4, open: pitch("E1"), midi: 28 },
  ],
  highestFret: 20,
  capo: 0,
} as const satisfies Instrument;
const bass = { ...setup, standardBass: true } as const;

test("uses a positive bass tag only when the projected physical setup agrees", () => {
  expect(isStandardBass(bass)).toBe(true);
  expect(hasValidStandardBassClaim(bass)).toBe(true);
  expect(isStandardBass(setup)).toBe(false);
  expect(hasValidStandardBassClaim(setup)).toBe(true);
  expect(isStandardBass(undefined)).toBe(false);
  expect(hasValidStandardBassClaim(undefined as unknown as Instrument)).toBe(false);
});

test.each([
  { ...bass, standardBass: false },
  { ...bass, standardBass: "true" },
  { ...bass, standardBass: undefined },
  { ...bass, kind: "pitched" },
  { ...bass, electricGuitar: true },
  { ...bass, electricGuitar: false },
  { ...bass, capo: 1 },
  { ...bass, highestFret: 21 },
  { ...bass, strings: null },
  { ...bass, strings: [null, ...setup.strings.slice(1)] },
  { ...bass, strings: setup.strings.slice(0, 3) },
  { ...bass, strings: setup.strings.toReversed() },
  { ...bass, strings: [{ ...setup.strings[0], string: 2 }, ...setup.strings.slice(1)] },
  { ...bass, strings: [{ ...setup.strings[0], midi: 55 }, ...setup.strings.slice(1)] },
  { ...bass, strings: [{ ...setup.strings[0], open: null }, ...setup.strings.slice(1)] },
  { ...bass, strings: [{ ...setup.strings[0], open: pitch("Abb2") }, ...setup.strings.slice(1)] },
])("rejects a malformed or contradictory bass claim %#", (value: unknown) => {
  const instrument = value as Instrument;
  expect(isStandardBass(instrument)).toBe(false);
  expect(hasValidStandardBassClaim(instrument)).toBe(false);
});

function sparseBass(): ScoreWindow {
  const base = scoreWindow(bass, [
    {
      name: "bass",
      clef: "bassOctaveDown",
      key: -3,
      bars: [
        [
          [notes("open-event", "0", value("whole"), note("open", "E2", { string: 4, fret: 0 }))],
          [notes("upper-event", "0", value("whole"), note("upper", "G3", { string: 1, fret: 0 }))],
        ],
        [blank(), blank()],
      ],
    },
  ]);
  return {
    ...base,
    parts: base.parts.map((part) => ({
      ...part,
      staves: part.staves.map((staff) => ({
        ...staff,
        bars: staff.bars.map((bar) => ({
          ...bar,
          ladder: [
            { place: -2, pitch: pitch("E2") },
            { place: 19, pitch: pitch("Eb5") },
          ],
          voices: bar.voices.map((lane) => ({ ...lane, voice: lane.voice === 1 ? 1 : 4 })),
        })),
      })),
    })),
  };
}

test("refuses to render a contradictory bass as an ordinary fretted instrument", async () => {
  const renderer = createAlphaTabRenderer();
  try {
    const score = sparseBass();
    const parts = score.parts.map((part) => ({ ...part, instrument: { ...bass, capo: 1 } }));
    await expect(renderer.layout({ score: { ...score, parts }, width: 800, scale: 1 })).rejects.toThrow(
      "invalid standard bass projection",
    );
  } finally {
    renderer.dispose();
  }
});

test.each([1, 1.5])("leaves blank bass ledger places available at scale %s", async (scale) => {
  const renderer = createAlphaTabRenderer();
  try {
    const layout = await renderer.layout({ score: sparseBass(), width: 800, scale });
    const staff = linesOf(layout, "m2", "staff", "bass");
    const x = layout.geometry.cells.find(
      ({ staff, measure, voice }) => staff === "bass" && measure === "m2" && voice === 4,
    )?.x;
    if (x === undefined) throw new Error("Missing geometry for Voice 4.");
    for (const place of [-2, 19]) {
      const center = staff.top + (4 - place / 2) * staff.gap;
      for (const offset of [-0.24, 0, 0.24]) {
        const y = center + offset * staff.gap;
        expect(placeAt(staff, y)).toBe(place);
        expect(linesAt(layout.geometry, x, y)).toBe(staff);
      }
    }
  } finally {
    renderer.dispose();
  }
});

test("dims inactive bass voice ink while preserving linked geometry", async () => {
  const renderer = createAlphaTabRenderer();
  try {
    const score = sparseBass();
    const neutral = await renderer.layout({ score, width: 800, scale: 1 });
    const focused = await renderer.layout({ score, width: 800, scale: 1, voiceFocus: { staff: "bass", voice: 4 } });
    expect(focused.geometry).toEqual(neutral.geometry);
    expect(textsOf(focused)).toEqual(textsOf(neutral));
    const svg = focused.pieces.map(({ svg }) => svg).join("");
    const glyphs = [...svg.matchAll(/<text\b[^>]* fill="rgba\(0,0,0,[^"]*\)"[^>]*>([^<]*)<\/text>/g)].map(
      ([, text]) => text,
    );
    expect(glyphs).toEqual([`&#${SIGN.natural};`, `&#${SIGN.headWhole};`, "0"]);
  } finally {
    renderer.dispose();
  }
});
