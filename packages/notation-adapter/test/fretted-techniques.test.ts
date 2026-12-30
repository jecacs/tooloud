import { expect, test } from "vitest";
import type { NoteView, ScoreWindow, View } from "../src/contract.ts";
import { createAlphaTabRenderer, noteAt, validScoreFrettedTechniques } from "../src/index.ts";
import { middleOf, signsOf, textsOf } from "./drawing.ts";
import { artificial, ghost, markedLabels, natural, picking, techniqueScore } from "./fretted-technique-score.ts";
import { GUITAR, guitar, notes, pitch, scoreWindow, value } from "./scores.ts";

const quarter = value("quarter");

async function render(score: ScoreWindow, width = 540, scale = 1) {
  const renderer = createAlphaTabRenderer();
  try {
    return await renderer.layout({ score, width, scale });
  } finally {
    renderer.dispose();
  }
}

function one(tone: NoteView, length = quarter) {
  return guitar([notes("one", "0", length, tone)]);
}

function boxOf(score: Awaited<ReturnType<typeof render>>, note: string, view: View) {
  const found = score.geometry.notes.find((box) => box.note === note && box.view === view);
  if (!found) throw new Error(`Missing ${view} note ${note}`);
  return found.box;
}

test.each([
  [320, 1],
  [760, 1.5],
])("prints each real label and head on the same note at width %s, scale %s", async (width, scale) => {
  const score = techniqueScore();
  const layout = await render(score, width, scale);
  expect(layout.geometry.notes).toHaveLength(16);
  for (const [name, label, event] of markedLabels) {
    const tab = boxOf(layout, name, "tab");
    const labels = textsOf(layout).filter(
      ({ x, y }) => x >= tab.x - 0.01 && x < tab.x + tab.width && Math.abs(y - tab.y - tab.height / 2) < 0.01,
    );
    expect(labels.map(({ text }) => text.replace(/&lt;/g, "<").replace(/&gt;/g, ">"))).toContain(label);
    for (const view of ["staff", "tab"] as const) {
      const { x, y } = middleOf(layout, name, view);
      expect(noteAt(layout.geometry, x, y), `${name} in ${view}`).toMatchObject({ note: name, event, view });
    }
  }
  expect(textsOf(layout).some(({ text }) => /^-\d+$/.test(text))).toBe(false);
  for (const code of [0xe0dc, 0xe0de, 0xe220, 0xe221, 0xe222]) {
    expect(signsOf(layout).filter((glyph) => glyph.code === code)).toHaveLength(1);
  }
  const heads = ["natural", "ghost", "plain"].map((name) => boxOf(layout, name, "staff"));
  expect(new Set(heads.map(({ y, height }) => Math.round((y + height / 2) * 100))).size).toBe(1);
  expect(new Set(heads.map(({ x }) => x)).size).toBe(3);
});

test("changing a natural harmonic leaves the written pitch and actual string in place", async () => {
  const { harmonic: _, articulation: __, ...ordinary } = natural;
  const [unmarked, marked] = await Promise.all([render(one(ordinary)), render(one(natural))]);
  expect(middleOf(marked, natural.note, "staff").y).toBe(middleOf(unmarked, natural.note, "staff").y);
  expect(middleOf(marked, natural.note, "tab").y).toBe(middleOf(unmarked, natural.note, "tab").y);
  expect(boxOf(marked, natural.note, "tab").width).toBeGreaterThan(boxOf(unmarked, natural.note, "tab").width);
  expect(signsOf(marked).filter(({ code }) => code === 0xe0dc)).toHaveLength(1);
  expect(signsOf(unmarked).filter(({ code }) => code === 0xe0a4)).toHaveLength(1);
});

test("checks harmonic provenance, physical range and conflicting owners", async () => {
  const { harmonic: _, ...missing } = natural;
  for (const tone of [
    missing,
    { ...natural, harmonic: { key: 71, touch: 7 } },
    { ...natural, harmonic: { key: 83, touch: 19 } },
    { ...natural, harmonic: { key: 128, touch: 7 } },
    { ...natural, harmonic: { key: 83, touch: 7, extra: true } },
    { ...natural, stop: { string: 1, fret: 6 }, midi: 70, sounding: pitch("Bb4") },
    { ...natural, stop: { string: 9, fret: 7 } },
    { ...natural, midi: 83, sounding: pitch("B5") },
    { ...natural, tieFrom: "before" },
    { ...natural, tieTo: "after" },
    { ...natural, tieEndpoint: true },
    { ...natural, letRing: true },
    { ...natural, palmMute: true },
    { ...natural, vibrato: "wide" },
    {
      ...natural,
      bend: [
        [0, 0],
        [100, 2],
      ],
    },
    { ...natural, transitionTo: { note: "after", kind: "shiftSlide" } },
    { ...ghost, harmonic: { key: 83, touch: 7 } },
    { ...ghost, articulation: "dead", harmonic: { key: 83, touch: 7 } },
  ] as const) {
    const score = one(tone);
    expect(validScoreFrettedTechniques(score)).toBe(false);
    await expect(render(score)).rejects.toThrow("invalid fretted technique");
  }
  expect(
    validScoreFrettedTechniques(
      scoreWindow({ kind: "pitched" }, [
        { name: "piano", clef: "treble", key: 0, bars: [[[notes("one", "0", quarter, natural)]]] },
      ]),
    ),
  ).toBe(false);
  const high = { ...artificial, midi: 71, sounding: pitch("B4"), harmonic: { key: 83, touch: 22 } };
  expect(
    validScoreFrettedTechniques(
      scoreWindow({ ...GUITAR, capo: 2 }, [
        { name: "guitar", clef: "trebleOctaveDown", key: 0, bars: [[[notes("one", "0", quarter, high)]]] },
      ]),
    ),
  ).toBe(false);
  const withBar = { ...notes("one", "0", quarter, ghost), tremoloBarVibrato: "wide" as const };
  expect(validScoreFrettedTechniques(guitar([withBar]))).toBe(false);
  expect(validScoreFrettedTechniques(one(artificial))).toBe(true);
});

test("requires exact time for at least two attacks per picked tone", () => {
  for (const [index, duration] of ["eighth", "sixteenth", "thirtySecond"].entries()) {
    const tone = picking[index];
    if (!tone) throw new Error("Missing picking sample");
    const base = duration as "eighth" | "sixteenth" | "thirtySecond";
    expect(validScoreFrettedTechniques(one(tone, value(base)))).toBe(false);
    expect(validScoreFrettedTechniques(one(tone, value(base, 1)))).toBe(true);
    expect(validScoreFrettedTechniques(one(tone, value(base, 0, { actual: 3, normal: 2 })))).toBe(false);
  }
});
