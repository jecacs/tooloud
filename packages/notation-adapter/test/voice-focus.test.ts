import { expect, test } from "vitest";
import type { Cell, Instrument, Layout, LayoutRequest, ScoreWindow } from "../src/contract.ts";
import { createAlphaTabRenderer } from "../src/index.ts";
import { creditsOf, linePiecesOf, SIGN, signsOf, textsOf } from "./drawing.ts";
import { blank, GUITAR, note, notes, pitch, rest, scoreWindow, space, value } from "./scores.ts";

const eighth = value("eighth");
const quarter = value("quarter");
const half = value("half");
const whole = value("whole");
const triplet = value("eighth", 0, { actual: 3, normal: 2 });
const dotted = value("quarter", 2);
const black = "#000000";
const dim = "rgba(0,0,0,0.4117647058823529)";

function voices(slots: readonly number[], bars: readonly (readonly (readonly Cell[])[])[], first = 1): ScoreWindow {
  const score = scoreWindow(GUITAR, [{ name: "guitar", clef: "trebleOctaveDown", key: 0, bars }], {
    first,
    measureCount: 20,
  });
  return {
    ...score,
    measures: score.measures.map((head) => ({ ...head, section: "Entrance" })),
    parts: score.parts.map((part) => ({
      ...part,
      staves: part.staves.map((staff) => ({
        ...staff,
        bars: staff.bars.map((bar) => ({
          ...bar,
          voices: bar.voices.map((slot, index) => ({ ...slot, voice: slots[index] ?? slot.voice })),
        })),
      })),
    })),
  };
}

const svg = ({ pieces }: Layout) => pieces.map((piece) => piece.svg).join("");
const sign = (code: number) => `&#${code};`;

function fills(layout: Layout, label: string): string[] {
  return [...svg(layout).matchAll(/<text\b([^>]*)>([^<]*)<\/text>/g)].flatMap(([, attributes = "", text]) =>
    text === label ? [attributes.match(/\bfill="([^"]*)"/)?.[1] ?? black] : [],
  );
}

async function render(score: ScoreWindow, voiceFocus?: LayoutRequest["voiceFocus"], scale = 1): Promise<Layout> {
  const renderer = createAlphaTabRenderer();
  try {
    return await renderer.layout({ score, width: 820 * scale, scale, ...(voiceFocus && { voiceFocus }) });
  } finally {
    renderer.dispose();
  }
}

const focus = (voice: number, staff = "guitar") => ({ staff, voice });

function expectSameFootprint(layout: Layout, neutral: Layout) {
  expect([layout.width, layout.height]).toEqual([neutral.width, neutral.height]);
  expect(layout.geometry).toEqual(neutral.geometry);
  expect(layout.pieces.map(({ box }) => box)).toEqual(neutral.pieces.map(({ box }) => box));
  expect(linePiecesOf(layout)).toEqual(linePiecesOf(neutral));
  expect(creditsOf(layout)).toEqual(creditsOf(neutral));
  expect(signsOf(layout)).toEqual(signsOf(neutral));
  expect(textsOf(layout)).toEqual(textsOf(neutral));
  const tieShape = (layout: Layout) =>
    [...svg(layout).matchAll(/<path data-tie=[^>]+?\/>/g)].map(([tie]) => tie.replace(/ fill="[^"]*"/, ""));
  expect(tieShape(layout)).toEqual(tieShape(neutral));
}

test.each([0.75, 1.25, 2])(
  "keeps shared engraving intact and dims both written views of a sparse lane at scale %s",
  async (scale) => {
    const upper = [
      notes("dead", "0", eighth, { ...note("dead", "E5", { string: 1, fret: 0 }), articulation: "dead" }),
      notes("up", "1/2", eighth, note("up", "G5", { string: 1, fret: 3 })),
      space("1", quarter),
      space("2", half),
    ];
    const lower = [
      notes("octave", "0", eighth, note("octave", "E6", { string: 1, fret: 12 })),
      notes("sharp", "1/2", eighth, note("sharp", "G#5", { string: 1, fret: 4 })),
      ...["1", "4/3", "5/3"].map((onset, i) =>
        notes(`tuplet ${i}`, onset, triplet, note(`tuplet ${i}`, "D5", { string: 2, fret: 3 })),
      ),
      space("2", half),
    ];
    const score = voices(
      [1, 4],
      [
        [upper, lower],
        [blank(), blank()],
      ],
    );
    const control = await render(score, undefined, scale);
    const byFirst = await render(score, focus(1), scale);
    const byFourth = await render(score, focus(4), scale);
    for (const drawing of [byFirst, byFourth]) {
      expectSameFootprint(drawing, control);
      for (const label of [sign(SIGN.gClef8vb), sign(SIGN.tabClef), sign(SIGN.four), "Entrance", "1"]) {
        expect(fills(drawing, label)).not.toHaveLength(0);
        expect(fills(drawing, label)).toEqual(fills(control, label));
      }
    }
    expect(fills(byFirst, "x")).toEqual([black]);
    expect(fills(byFourth, "x")).toEqual([dim]);
    expect(fills(byFirst, "12")).toEqual([dim]);
    expect(fills(byFourth, "12")).toEqual([black]);
    expect(fills(byFirst, sign(0xe0aa))).toEqual([black]);
    expect(fills(byFourth, sign(0xe0aa))).toEqual([dim]);
    expect(fills(byFirst, sign(SIGN.headBlack))).toEqual([dim, dim, dim, dim, dim, black]);
    expect(fills(byFirst, sign(SIGN.sharp))).toEqual([dim]);
    expect(fills(byFirst, sign(SIGN.tupletThree))).toEqual([dim]);
    expect(svg(byFirst)).toMatch(/<rect [^>]+ fill="rgba\(0,0,0,/); // Stems
    expect(svg(byFirst)).toMatch(/<path [^>]+ fill="rgba\(0,0,0,/); // Beams
  },
);

test("supports a silent active slot, all four numbers, and neutral or unrelated targets", async () => {
  const line = (n: number, bar: string, fret = n + 4) => [
    notes(`event ${bar} ${n}`, "0", whole, note(`note ${bar} ${n}`, "F5", { string: n, fret })),
  ];
  const target = voices(
    [1, 2, 3, 4],
    [
      [line(1, "a"), line(2, "a"), line(3, "a"), line(4, "a")],
      [line(1, "b"), line(2, "b"), blank(), line(4, "b")],
    ],
  );
  const other = voices(
    [1, 4],
    [
      [line(1, "c", 17), line(4, "c", 20)],
      [line(1, "d", 17), line(4, "d", 20)],
    ],
  ).parts.map((part) => ({
    ...part,
    part: "other",
    staves: part.staves.map((staff) => ({ ...staff, staff: "another guitar" })),
  }));
  const both = { ...target, parts: [...target.parts, ...other] };
  const control = await render(both);
  const expectNeutral = async (target: ScoreWindow, context: LayoutRequest["voiceFocus"], neutral: Layout) => {
    const layout = await render(target, context);
    expectSameFootprint(layout, neutral);
    expect(svg(layout)).not.toContain(dim);
  };
  await expectNeutral(both, focus(2, "another guitar"), control);
  await expectNeutral(both, focus(1, "absent"), control);
  const keyboard = {
    ...both,
    parts: both.parts.map((part) => ({ ...part, instrument: { kind: "pitched" as const } })),
  };
  await expectNeutral(keyboard, focus(1), await render(keyboard));
  const solo = voices([1], [[line(1, "solo")]]);
  await expectNeutral(solo, focus(1), await render(solo));
  for (const active of [1, 2, 3, 4]) {
    const layout = await render(both, focus(active));
    expectSameFootprint(layout, control);
    for (const n of [1, 2, 3, 4]) {
      const tone = n === active ? black : dim;
      expect(fills(layout, String(n + 4))).toEqual(n === 3 ? [tone] : [tone, tone]);
    }
    expect(fills(layout, "17")).toEqual([black, black]);
    expect(fills(layout, "20")).toEqual([black, black]);
  }
});

const profileExercise = () => {
  const from = note("tied start", "D5", { string: 2, fret: 3 });
  const to = note("tied end", "D5", { string: 2, fret: 3 });
  const score = voices(
    [1, 4],
    [
      [
        [
          notes("upper attack", "0", quarter, note("upper", "E5", { string: 1, fret: 0 })),
          space("1", quarter),
          space("2", half),
        ],
        [
          notes("tie start", "0", quarter, { ...from, tieTo: to.note }),
          notes("tie end", "1", quarter, { ...to, tieFrom: from.note }),
          rest("lower rest", "2", half),
        ],
      ],
    ],
  );
  // Use one complete bar to compare deterministic SVG without the batched attribution outline.
  return { ...score, measureCount: 1 };
};

function withInstrument(score: ScoreWindow, instrument: Instrument): ScoreWindow {
  return { ...score, parts: score.parts.map((part) => ({ ...part, instrument })) };
}

const dropD = [...GUITAR.strings.slice(0, 5), { string: 6, open: pitch("D2"), midi: 38 }];
const respelledE = [...GUITAR.strings.slice(0, 5), { string: 6, open: pitch("Fb2"), midi: 40 }];

test.each([
  ["Drop D", dropD],
  ["enharmonic F-flat", respelledE],
] as const)("keeps an untagged %s neck neutral when the adapter receives a voice focus", async (_profile, strings) => {
  const score = withInstrument(profileExercise(), { ...GUITAR, strings });
  const neutral = await render(score);
  const focused = await render(score, focus(1));
  expect(focused.geometry).toEqual(neutral.geometry);
  expect(fills(focused, "3"), "unsupported target's TAB ink").toEqual([black, black]);
  expect(svg(focused)).not.toContain(dim);
  expect(focused).toEqual(neutral);
});

test.each([
  ["standard guitar", GUITAR],
  ["standard guitar at capo 3", { ...GUITAR, capo: 3 }],
  ["tagged Drop D electric guitar", { ...GUITAR, electricGuitar: true, highestFret: 24, strings: dropD }],
  [
    "tagged seven-string electric guitar",
    {
      ...GUITAR,
      electricGuitar: true,
      highestFret: 24,
      strings: [...dropD, { string: 7, open: pitch("A1"), midi: 33 }],
    },
  ],
] as const)("keeps focused staff and TAB ink on a supported %s", async (_profile, instrument) => {
  const score = withInstrument(profileExercise(), instrument);
  const neutral = await render(score);
  const focused = await render(score, focus(1));
  expectSameFootprint(focused, neutral);
  expect(fills(focused, "0")).toEqual([black]);
  expect(fills(focused, "3")).toEqual([dim, dim]);
  expect(fills(focused, sign(SIGN.headBlack)).sort()).toEqual([black, dim, dim]);
  expect(fills(focused, sign(0xe4e4))).toEqual([dim]);
  const ties = [...svg(focused).matchAll(/<path data-tie="(staff|tab)"[^>]+ fill="([^"]+)"/g)];
  expect(ties.map(([, view, color]) => [view, color]).sort()).toEqual([
    ["staff", dim],
    ["tab", dim],
  ]);
});

test("only coalesced rests belonging to the active slot keep their bodies and both dots dark", async () => {
  const extra = value("quarter", 1, { actual: 3, normal: 2 });
  const score = voices(
    [1, 2, 4],
    [
      [blank(), [rest("shared 2", "0", dotted)], [rest("shared 4", "0", dotted)]],
      [[rest("active half", "0", half)], blank(), [rest("distinct 4", "0", dotted)]],
      [[rest("straight", "0", quarter)], blank(), [rest("same ticks", "0", extra)]],
    ],
  );
  const control = await render(score);
  const first = await render(score, focus(1));
  const fourth = await render(score, focus(4));
  expectSameFootprint(first, control);
  expectSameFootprint(fourth, control);
  const ink = (event: string) => control.geometry.cells.find((cell) => cell.event === event)?.restInk;
  expect(ink("shared 2")).toHaveLength(3);
  expect(ink("shared 2")).toEqual(ink("shared 4"));
  expect(ink("active half")).toHaveLength(1);
  expect(ink("active half")).not.toEqual(ink("distinct 4"));
  expect(ink("straight")).toHaveLength(1);
  expect(ink("straight")).toEqual(ink("same ticks"));
  expect(fills(first, sign(SIGN.restQuarter))).toEqual([dim, dim, black]);
  expect(fills(first, sign(SIGN.dot))).toEqual([dim, dim, dim, dim]);
  expect(fills(fourth, sign(SIGN.restQuarter))).toEqual([black, black, black]);
  expect(fills(fourth, sign(SIGN.dot))).toEqual([black, black, black, black]);
  expect(fills(fourth, sign(0xe4e4))).toEqual([dim]);
});

test("a shared accidental stays dark in either direction and a distinct spelling remains in its voice", async () => {
  const score = voices(
    [1, 4],
    [
      [
        [notes("unison 1", "0", quarter, note("sharp 1", "F#5", { string: 1, fret: 2 })), space("1", quarter)],
        [
          notes(
            "unison 4",
            "0",
            quarter,
            note("sharp 4", "F#5", { string: 2, fret: 7 }),
            note("flat 4", "Bb4", { string: 3, fret: 3 }),
          ),
        ],
      ],
    ],
  );
  const control = await render(score);
  const first = await render(score, focus(1));
  const fourth = await render(score, focus(4));
  for (const layout of [first, fourth]) {
    expectSameFootprint(layout, control);
    expect(fills(layout, sign(SIGN.sharp))).toEqual([black]);
  }
  expect(fills(first, sign(SIGN.flat))).toEqual([dim]);
  expect(fills(fourth, sign(SIGN.flat))).toEqual([black]);

  const separate = voices(
    [1, 4],
    [
      [
        [notes("early", "0", quarter, note("sharp early", "F#5", { string: 1, fret: 2 }))],
        [space("0", quarter), notes("late", "1", quarter, note("sharp late", "F#5", { string: 2, fret: 7 }))],
      ],
    ],
  );
  expect(fills(await render(separate, focus(4)), sign(SIGN.sharp))).toEqual([dim]);
});

test.each(["letRing", "palmMute"] as const)(
  "staff-wide and voice-specific mf preserve distinct ownership near %s",
  async (technique) => {
    const score = voices(
      [1, 3, 4],
      [
        [
          [
            notes("staff attack", "0", quarter, {
              ...note("staff note", "F#5", { string: 1, fret: 2 }),
              [technique]: true,
            }),
          ],
          blank(),
          [
            notes("voice attack", "0", quarter, {
              ...note("voice note", "B4", { string: 2, fret: 0 }),
              [technique]: true,
            }),
          ],
        ],
      ],
    );
    const marked: ScoreWindow = {
      ...score,
      parts: score.parts.map((part) => ({
        ...part,
        staves: part.staves.map((staff) => ({
          ...staff,
          bars: staff.bars.map((bar) => ({
            ...bar,
            dynamics: [
              { onset: "0", voice: null, level: "mf" },
              { onset: "0", voice: 4, level: "mf" },
            ],
          })),
        })),
      })),
    };
    const control = await render(marked);
    const first = await render(marked, focus(1));
    const fourth = await render(marked, focus(4));
    const silent = await render(marked, focus(3));
    const mf = sign(0xe52d);
    const effect = technique === "letRing" ? "LetRing" : "P.M.";
    expectSameFootprint(first, control);
    expectSameFootprint(fourth, control);
    expectSameFootprint(silent, control);
    expect(fills(first, mf)).toEqual([black, dim]);
    expect(fills(fourth, mf)).toEqual([black, black]);
    expect(fills(first, effect)).toEqual([black, dim]);
    expect(fills(fourth, effect)).toEqual([dim, black]);
    expect(fills(silent, mf)).toEqual([black, dim]);
    expect(fills(silent, effect)).toEqual([dim, dim]);
  },
);

test("full and window-clipped ties keep their original path and pointer metadata in both views", async () => {
  function lane(n: number) {
    const attack = note(`${n}a`, n === 1 ? "E5" : "B4", { string: n === 1 ? 1 : 2, fret: 0 });
    const reply = note(`${n}b`, n === 1 ? "E5" : "B4", { string: n === 1 ? 1 : 2, fret: 0 });
    return [
      notes(`${n} attack`, "0", quarter, { ...attack, tieFrom: `${n} previous`, tieTo: reply.note }),
      notes(`${n} reply`, "1", quarter, { ...reply, tieFrom: attack.note, tieTo: `${n} following` }),
      space("2", half),
    ];
  }
  const score = voices([1, 4], [[lane(1), lane(4)]], 7);
  const control = await render(score);
  const layout = await render(score, focus(4));
  expectSameFootprint(layout, control);
  const arcs = [
    ...svg(layout).matchAll(/<path data-tie="(staff|tab)" d="([^"]+)" fill="([^"]+)" pointer-events="none"\/>/g),
  ];
  for (const view of ["staff", "tab"]) {
    const colors = arcs.filter(([, system]) => system === view).map(([, , , fill]) => fill);
    expect(colors.filter((fill) => fill === "#000")).toHaveLength(3);
    expect(colors.filter((fill) => fill === dim)).toHaveLength(3);
  }
});
