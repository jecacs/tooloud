import { Settings } from "@coderline/alphatab/core";
import { expect, test } from "vitest";
import { createAlphaTabRenderer, isBend, type NoteView, noteAt, validScoreBends } from "../src/index.ts";
import { buildDrawing } from "../src/model.ts";
import { bendScore, earlyPeak, first, latePeak, release, rise } from "./bend-score.ts";
import { middleOf, signsOf } from "./drawing.ts";
import { blank, GUITAR, guitar, pitch, scoreWindow, value } from "./scores.ts";

const views = ["staff", "tab"] as const;

test("admits integer curves including pre-bends and releases", () => {
  for (const curve of [
    rise,
    earlyPeak,
    latePeak,
    release,
    [
      [0, 12],
      [100, 12],
    ],
    [
      [0, 0],
      [1, 0],
      [100, 1],
    ],
  ]) {
    expect(isBend(curve)).toBe(true);
  }
});

test("rejects malformed, unordered, out-of-bounds and unraised contours", () => {
  for (const curve of [
    "off",
    null,
    { 0: [0, 0], 1: [100, 4], length: 2 },
    Array(3),
    [[0, 4]],
    [
      [0, 0],
      [25, 2],
      [50, 4],
      [75, 2],
      [100, 0],
    ],
    [
      [1, 0],
      [100, 4],
    ],
    [
      [0, 0],
      [99, 4],
    ],
    [
      [0, 0],
      [60, 2],
      [60, 4],
      [100, 0],
    ],
    [
      [0, 0],
      [75, 4],
      [50, 2],
      [100, 0],
    ],
    [
      [0, 0],
      [25.5, 2],
      [100, 0],
    ],
    [
      [0, 0],
      [100, 13],
    ],
    [
      [0, 0],
      [100, -1],
    ],
    [
      [0, 0],
      [100, 1.5],
    ],
    [
      [0, 0],
      [100, "4"],
    ],
    [
      [0, 0],
      [100, Number.NaN],
    ],
    [
      [0, 0],
      [100, 0],
    ],
    [[0, 0], [100]],
    [
      [0, 0],
      [100, 4, 0],
    ],
  ]) {
    expect(isBend(curve)).toBe(false);
  }
});

const whole = value("whole");
const attack = (tone: NoteView) =>
  ({ kind: "notes", event: "attack", onset: "0", value: whole, notes: [tone] }) as const;
const bent = { ...first, bend: rise };

test("refuses malformed score nesting without throwing, including when there are no bends", () => {
  const score = guitar([attack(first)]);
  const [part] = score.parts;
  const [staff] = part?.staves ?? [];
  const [bar] = staff?.bars ?? [];
  const [voice] = bar?.voices ?? [];
  if (!part || !staff || !bar || !voice) throw new Error("Missing test fixture.");

  const withPart = (entry: unknown) => ({ ...score, parts: [entry] });
  const withStaff = (entry: unknown) => withPart({ ...part, staves: [entry] });
  const withBar = (entry: unknown) => withStaff({ ...staff, bars: [entry] });
  const withVoice = (entry: unknown) => withBar({ ...bar, voices: [voice, entry] });
  const withCell = (entry: unknown) => withVoice({ ...voice, cells: [entry] });
  const invalid = [
    ["score", null],
    ["parts", { ...score, parts: {} }],
    ["part entry", withPart(null)],
    ["instrument", withPart({ ...part, instrument: null })],
    ["staves", withPart({ ...part, staves: null })],
    ["staff entry", withStaff(null)],
    ["bars", withStaff({ ...staff, bars: undefined })],
    ["bar entry", withBar(null)],
    ["voices", withBar({ ...bar, voices: {} })],
    ["voice entry", withVoice(null)],
    ["cells", withVoice({ ...voice, cells: {} })],
    ["cell entry", withCell(null)],
    ["cell kind", withCell({ kind: "note", notes: [first] })],
    ["notes", withCell({ ...attack(first), notes: {} })],
    ["note entry", withCell({ ...attack(first), notes: [null] })],
    ["note identity", withCell({ ...attack(first), notes: [{}] })],
  ] as const;
  for (const [name, candidate] of invalid) {
    expect(validScoreBends(candidate), name).toBe(false);
  }
  expect(validScoreBends(score)).toBe(true);
  expect(validScoreBends(guitar(blank()))).toBe(true);
});

test("rejects impossible bend projections before creating geometry", async () => {
  const invalid = [
    { bend: null } as unknown as Partial<NoteView>,
    { stop: null },
    { written: null },
    { sounding: null },
    { written: { step: "C", octave: 5, alteration: 7 } },
    { sounding: { step: "C", octave: 4, alteration: 7 } },
    { written: { step: "C", octave: 10, alteration: 0 } },
    { written: { step: { toString: null }, octave: 5, alteration: 0 } } as unknown as Partial<NoteView>,
    { midi: null },
    { midi: 68 },
    { percussion: "Click" },
    { stop: { string: 1, fret: 0 }, midi: 64, written: pitch("E5"), sounding: pitch("E4") },
    { stop: { string: 1, fret: 23 }, midi: 87, written: pitch("Eb7"), sounding: pitch("Eb6") },
    { letRing: true },
    { palmMute: true },
    { articulation: "dead" },
    { articulation: "accent" },
    { vibrato: "wide" },
    { tieTo: "sibling" },
    { tieFrom: "sibling" },
    { tieEndpoint: true },
    { transitionFrom: { note: "sibling", kind: "shiftSlide" } },
    { transitionTo: { note: "sibling", kind: "hammerOn" } },
  ] as const;
  const renderer = createAlphaTabRenderer();
  try {
    const scores = [
      ...invalid.map((fields) => guitar([attack({ ...bent, ...fields })])),
      guitar([{ ...attack(bent), tremoloBarVibrato: "wide" }]),
      scoreWindow({ kind: "pitched" }, [{ name: "staff", clef: "treble", key: 0, bars: [[[attack(bent)]]] }]),
    ];
    for (const score of scores) {
      expect(validScoreBends(score)).toBe(false);
      await expect(renderer.layout({ score, width: 760, scale: 1 })).rejects.toThrow("The score has an invalid bend.");
    }
  } finally {
    renderer.dispose();
  }
});

test("checks true stopped pitch and the half-semitone MIDI boundary", () => {
  const instrument = {
    ...GUITAR,
    strings: GUITAR.strings.map((string) =>
      string.string === 1 ? { ...string, midi: 125, open: pitch("F9") } : string,
    ),
  };
  const nearTop = { ...bent, written: pitch("F#9"), sounding: pitch("F#9"), midi: 126, stop: { string: 1, fret: 1 } };
  const score = (height: number) =>
    scoreWindow(instrument, [
      {
        name: "guitar",
        clef: "treble",
        key: 0,
        bars: [
          [
            [
              attack({
                ...nearTop,
                bend: [
                  [0, 0],
                  [100, height],
                ],
              }),
            ],
          ],
        ],
      },
    ]);
  expect(validScoreBends(score(2))).toBe(true);
  expect(validScoreBends(score(3))).toBe(false);
});

test("independent contour timing survives layout without alphaTab bends or changed note spelling", async () => {
  const renderer = createAlphaTabRenderer();
  try {
    const score = bendScore(earlyPeak);
    const before = structuredClone(score);
    const { notes: drawn } = buildDrawing(score, new Settings());
    expect([...drawn].every(([note]) => !note.hasBend)).toBe(true);

    const render = (window: typeof score) => renderer.layout({ score: window, width: 760, scale: 1 });
    const early = await render(score);
    const late = await render(bendScore(latePeak));
    const plain = await render(bendScore());
    expect(early.geometry).toEqual(late.geometry);
    expect(early.pieces.map(({ svg }) => svg).join("")).not.toEqual(late.pieces.map(({ svg }) => svg).join(""));
    expect(signsOf(early).map(({ code }) => code)).toEqual(signsOf(plain).map(({ code }) => code));
    expect(signsOf(early).some(({ code }) => code === 0xe260)).toBe(true); // The written E-flat.
    for (const view of views) {
      for (const [name, event] of [
        ["first", "chord"],
        ["sibling", "chord"],
        ["lowerVoice", "lower"],
        ["edge", "last"],
      ]) {
        const { x, y } = middleOf(early, name ?? "", view);
        expect(noteAt(early.geometry, x, y)).toMatchObject({ note: name, event, view });
      }
    }
    expect(score).toEqual(before);
    const empty = await render(guitar(blank()));
    expect([...plain.pieces, ...empty.pieces].some(({ svg }) => svg.includes("data-bend="))).toBe(false);
  } finally {
    renderer.dispose();
  }
});
