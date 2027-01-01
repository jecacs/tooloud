import { model, Settings } from "@coderline/alphatab/core";
import { expect, test, vi } from "vitest";
import { planAccidentals } from "../src/accidentals.ts";
import { createAlphaTabRenderer } from "../src/alphatab.ts";
import type { Cell, Exact, Layout, ScoreWindow } from "../src/contract.ts";
import { noteAt, Stage } from "../src/index.ts";
import { buildDrawing } from "../src/model.ts";
import { headsOf, linesOf, middleOf, SIGN, signsOf, textsOf } from "./drawing.ts";
import { blank, drum, GUITAR, note, notes, pitch, rest, scoreWindow, space, value } from "./scores.ts";

const quarter = value("quarter");
const accidentalCodes: readonly number[] = [SIGN.flat, SIGN.natural, SIGN.sharp, SIGN.doubleSharp, SIGN.doubleFlat];

function staggered(key: number, early: string, late: string, earlyVoice: number): ScoreWindow {
  const attack = (id: string, onset: string, written: string) =>
    notes(`${id}-event`, onset, quarter, note(id, written, { string: 1, fret: written === "F#5" ? 2 : 1 }));
  const first = attack("early", "0", early);
  const third = attack("late", "2", late);
  const voices = Array.from({ length: earlyVoice ? 2 : 1 }, blank);
  voices[earlyVoice === 2 ? 1 : 0]?.splice(0, 1, first);
  voices[earlyVoice === 1 ? 1 : 0]?.splice(2, 1, third);
  return scoreWindow(GUITAR, [{ name: "guitar", clef: "trebleOctaveDown", key, bars: [voices] }]);
}

const render = (score: ScoreWindow, width = 800) => createAlphaTabRenderer().layout({ score, width, scale: 1 });

/** Attribute a nearby written sign to the head it precedes, leaving the key apart. */
function signsNearHeads(layout: Layout, ids: readonly string[]) {
  const all = signsOf(layout).filter(({ code }) => accidentalCodes.includes(code));
  const result = ids.map((id) => {
    const center = middleOf(layout, id, "staff");
    const head = headsOf(layout).find(({ x, y }) => Math.abs(x - center.x) < 10 && Math.abs(y - center.y) < 1);
    if (!head) throw new Error(`Missing written head for ${id}.`);
    const adjacent = all.filter(({ x, y }) => head.x - x > 0 && head.x - x < 25 && Math.abs(head.y - y) < 1);
    for (const sign of adjacent) all.splice(all.indexOf(sign), 1);
    return adjacent.map(({ code }) => code);
  });
  return { byHead: result, other: all };
}

function signsAtHeads(layout: Layout, ids: readonly string[], expectedKey: readonly number[]) {
  const { byHead, other } = signsNearHeads(layout, ids);
  expect(
    other.map(({ code }) => code),
    "key signature",
  ).toEqual(expectedKey);
  return byHead;
}

test.each([
  { name: "G, Voice 2 first", key: 1, early: "F5", earlyVoice: 2, signs: [[SIGN.natural], []] },
  { name: "G, Voice 1 first", key: 1, early: "F5", earlyVoice: 1, signs: [[SIGN.natural], []] },
  { name: "G, one voice", key: 1, early: "F5", earlyVoice: 0, signs: [[SIGN.natural], []] },
  { name: "C, Voice 2 first", key: 0, early: "F#5", earlyVoice: 2, signs: [[SIGN.sharp], [SIGN.natural]] },
  { name: "C, Voice 1 first", key: 0, early: "F#5", earlyVoice: 1, signs: [[SIGN.sharp], [SIGN.natural]] },
])("prints staggered accidentals by attack in $name", async ({ key, early, earlyVoice, signs }) => {
  const layout = await render(staggered(key, early, "F5", earlyVoice));
  expect(middleOf(layout, "early", "staff").y).toBeCloseTo(middleOf(layout, "late", "staff").y);
  const frets = ["early", "late"].map((id) => {
    const box = layout.geometry.notes.find(({ note, view }) => note === id && view === "tab")?.box;
    if (!box) throw new Error(`Missing TAB box for ${id}.`);
    const centerY = box.y + box.height / 2;
    return textsOf(layout).find(({ x, y }) => Math.abs(x - box.x) < 0.01 && Math.abs(y - centerY) < 2)?.text;
  });
  expect(frets).toEqual([early === "F#5" ? "2" : "1", "1"]);
  expect(signsAtHeads(layout, ["early", "late"], key ? [SIGN.sharp] : []), "beats 1 and 3").toEqual(signs);
});

test.each([
  { name: "F sharp twice in G", key: 1, early: "F#5", signs: [[], []] },
  { name: "F sharp twice in C", key: 0, early: "F#5", signs: [[SIGN.sharp], []] },
  { name: "F natural then F sharp in C", key: 0, early: "F5", signs: [[], [SIGN.sharp]] },
])("uses the prevailing spelling for $name", async ({ key, early, signs }) => {
  const layout = await render(staggered(key, early, "F#5", 2));
  expect(middleOf(layout, "early", "staff").y).toBeCloseTo(middleOf(layout, "late", "staff").y);
  expect(signsAtHeads(layout, ["early", "late"], key ? [SIGN.sharp] : [])).toEqual(signs);
});

function plannedByName(score: ScoreWindow) {
  const drawing = buildDrawing(score, new Settings());
  return Object.fromEntries(
    [...planAccidentals(drawing).values()].flatMap(({ signs }) =>
      [...signs].map(([tone, sign]) => [drawing.notes.get(tone)?.view.note, sign]),
    ),
  );
}

function fractionalMeasure(earlyAt: Exact, lateAt: Exact): ScoreWindow {
  const triplet = value("eighth", 0, { actual: 3, normal: 2 });
  const eighth = value("eighth");
  return scoreWindow({ kind: "pitched" }, [
    {
      name: "guitar",
      clef: "treble",
      key: 0,
      bars: [
        [
          [space("0", eighth), notes("late-event", lateAt, eighth, note("late", "F5"))],
          [space("0", triplet), notes("early-event", earlyAt, triplet, note("early", "F#5"))],
        ],
      ],
    },
  ]);
}

test("orders scattered attacks by their exact rational onsets", async () => {
  const layout = await render(fractionalMeasure("1/3", "1/2"));
  expect(middleOf(layout, "early", "staff").x).toBeLessThan(middleOf(layout, "late", "staff").x);
  expect(signsAtHeads(layout, ["early", "late"], [])).toEqual([[SIGN.sharp], [SIGN.natural]]);
});

test("plans below a renderer tick even when the fractional offsets round to the same number", () => {
  expect(plannedByName(fractionalMeasure("1/2", "500000000000000001/1000000000000000000"))).toEqual({
    early: model.AccidentalType.Sharp,
    late: model.AccidentalType.Natural,
  });
});

function unisonMeasure(conflict: boolean, reverse = false): ScoreWindow {
  const up = [
    notes("first-c-event", "0", quarter, note("first-c", "C#5")),
    notes("upper-event", "1", quarter, note("upper", "F5")),
    space("2", quarter),
    notes("repeat-event", "3", quarter, note("repeat", "F#5")),
  ];
  const down = [
    space("0", quarter),
    notes("lower-event", "1", quarter, note("lower", conflict ? "F#5" : "F5")),
    notes("restatement-event", "2", quarter, note("restatement", "F#5")),
    notes("later-c-event", "3", quarter, note("later-c", "C#5")),
  ];
  return scoreWindow({ kind: "pitched" }, [
    { name: "guitar", clef: "treble", key: 1, bars: [reverse ? [down, up] : [up, down]] },
  ]);
}

test.each([false, true])("prints a single sign for identical simultaneous spellings (reversed %s)", async (reverse) => {
  const score = unisonMeasure(false, reverse);
  const owner = reverse ? "lower" : "upper";
  const copy = reverse ? "upper" : "lower";
  const plan = plannedByName(score);
  expect(plan[owner]).toBe(model.AccidentalType.Natural);
  expect(plan[copy]).toBe(model.AccidentalType.None);
  const layout = await render(score);
  expect(signsAtHeads(layout, [owner, "restatement", "repeat", "first-c", "later-c"], [SIGN.sharp])).toEqual([
    [SIGN.natural],
    [SIGN.sharp],
    [],
    [SIGN.sharp],
    [],
  ]);
});

test.each([false, true])("restates F after conflicting simultaneous spellings (reversed %s)", async (reverse) => {
  const score = unisonMeasure(true, reverse);
  expect(plannedByName(score)).toEqual({
    upper: model.AccidentalType.Natural,
    lower: model.AccidentalType.Sharp,
    restatement: model.AccidentalType.Sharp,
    repeat: model.AccidentalType.None,
    "first-c": model.AccidentalType.Sharp,
    "later-c": model.AccidentalType.None,
  });
  const layout = await render(score);
  expect(signsNearHeads(layout, ["restatement", "repeat", "first-c", "later-c"]).byHead).toEqual([
    [SIGN.sharp],
    [],
    [SIGN.sharp],
    [],
  ]);
});

test("compares distinct written positions and simultaneous rational onsets exactly", async () => {
  const equivalent = fractionalMeasure("1/2", "2/4");
  expect(plannedByName(equivalent)).toEqual({ early: model.AccidentalType.Sharp, late: model.AccidentalType.Natural });
  expect([...planAccidentals(buildDrawing(equivalent, new Settings())).values()][0]?.conflicts).toHaveLength(1);
  const distinct = fractionalMeasure("1/2", "500000000000000001/1000000000000000000");
  expect([...planAccidentals(buildDrawing(distinct, new Settings())).values()][0]?.conflicts).toHaveLength(0);

  const enharmonic = scoreWindow(GUITAR, [
    {
      name: "guitar",
      clef: "trebleOctaveDown",
      key: 1,
      bars: [
        [
          [notes("f-event", "0", quarter, note("f", "F#5", { string: 1, fret: 2 }))],
          [notes("g-event", "0", quarter, note("g", "Gb5", { string: 2, fret: 7 }))],
        ],
      ],
    },
  ]);
  expect(plannedByName(enharmonic)).toEqual({});
  const layout = await render(enharmonic);
  const halfSpace = linesOf(layout, "m1", "staff").gap / 2;
  expect(middleOf(layout, "f", "staff").y - middleOf(layout, "g", "staff").y).toBeCloseTo(halfSpace);
  expect(signsAtHeads(layout, ["f", "g"], [SIGN.sharp])).toEqual([[], [SIGN.flat]]);
});

test("forgets an unresolved simultaneous conflict at the next bar line", () => {
  const collision = [
    [notes("natural-event", "0", quarter, note("natural", "F5")), space("1", value("half")), space("3", quarter)],
    [notes("sharp-event", "0", quarter, note("sharp", "F#5")), space("1", value("half")), space("3", quarter)],
  ];
  const score = scoreWindow({ kind: "pitched" }, [
    {
      name: "guitar",
      clef: "treble",
      key: 1,
      bars: [
        collision,
        [
          [space("0", value("half")), notes("late-event", "2", quarter, note("late", "F#5"))],
          [notes("early-event", "0", quarter, note("early", "F#5")), space("1", value("half"))],
        ],
      ],
    },
  ]);
  expect(plannedByName(score)).toEqual({
    natural: model.AccidentalType.Natural,
    sharp: model.AccidentalType.Sharp,
    early: model.AccidentalType.None,
    late: model.AccidentalType.None,
  });
});

function layeredScore(): ScoreWindow {
  const chord = (prefix: string): Cell[][] => [
    [
      rest(`${prefix}-rest`, "0", quarter),
      space("1", quarter),
      notes(`${prefix}-late`, "2", quarter, note(`${prefix}-high-repeat`, "Bbb4"), note(`${prefix}-low-flat`, "Bb3")),
      space("3", quarter),
    ],
    [
      notes(
        `${prefix}-early`,
        "0",
        quarter,
        note(`${prefix}-high-double`, "Bbb4"),
        note(`${prefix}-low-natural`, "B3"),
        note(`${prefix}-single-voice`, "F##5"),
      ),
      space("1", value("half")),
      rest(`${prefix}-other-rest`, "3", quarter),
    ],
  ];
  const pair = (prefix: string, written: string): Cell[][] => [
    [space("0", value("half")), notes(`${prefix}-later`, "2", quarter, note(`${prefix}-late`, written))],
    [notes(`${prefix}-earlier`, "0", quarter, note(`${prefix}-early`, written))],
  ];
  const score = scoreWindow({ kind: "pitched" }, [
    { name: "high", clef: "treble", key: -1, bars: [chord("first"), chord("wrapped"), pair("changed", "Bb4")] },
    {
      name: "low",
      clef: "treble",
      key: -1,
      bars: [pair("low-first", "Bb4"), pair("low-next", "B4"), [blank(), blank()]],
    },
  ]);
  return {
    ...score,
    parts: score.parts.map((part) => ({
      ...part,
      staves: part.staves.map((staff) => ({
        ...staff,
        bars: staff.bars.map((bar) => ({
          ...bar,
          ...(staff.staff === "high" && bar.measure === "m3" && { writtenKey: 0, explicitKey: true }),
          voices: bar.voices.map((lane) => (lane.voice === 2 ? { ...lane, voice: 4 } : lane)),
        })),
      })),
    })),
  };
}

test("keeps accidentals local to an octave, a staff and the effective written key of each wrapped bar", async () => {
  const score = layeredScore();
  expect(plannedByName(score)).not.toHaveProperty("first-single-voice");
  const renderer = createAlphaTabRenderer();
  const request = { score, width: 250, scale: 1 };
  const neutral = await renderer.layout(request);
  expect(linesOf(neutral, "m2", "staff", "high").top).toBeGreaterThan(linesOf(neutral, "m1", "staff", "high").top);
  const focused = await renderer.layout({ ...request, voiceFocus: { staff: "high", voice: 4 } });
  expect(focused.geometry).toEqual(neutral.geometry);
  for (const layout of [neutral, focused]) {
    const ids = ["first", "wrapped"].flatMap((name) =>
      ["high-double", "high-repeat", "low-natural", "low-flat", "single-voice"].map((tone) => `${name}-${tone}`),
    );
    const { byHead, other } = signsNearHeads(layout, [
      ...ids,
      "changed-early",
      "changed-late",
      "low-first-early",
      "low-first-late",
      "low-next-early",
      "low-next-late",
    ]);
    const signatures = new Set(other);
    for (const measure of ["m1", "m2", "m3"]) {
      for (const staff of ["high", "low"]) {
        const { top, gap } = linesOf(layout, measure, "staff", staff);
        const firstCell = Math.min(
          ...layout.geometry.cells.filter((cell) => cell.staff === staff && cell.measure === measure).map(({ x }) => x),
        );
        const staffKey = other.filter(({ x, y }) => x < firstCell && y >= top && y <= top + 4 * gap);
        // AlphaTab prints a key cancellation when the upper staff moves to C.
        const code = measure === "m3" && staff === "high" ? SIGN.natural : SIGN.flat;
        expect(
          staffKey.map(({ code }) => code),
          `${staff} key in ${measure}`,
        ).toEqual([code]);
        for (const sign of staffKey) signatures.delete(sign);
      }
    }
    expect(signatures.size).toBe(0);
    expect(byHead).toEqual([
      [SIGN.doubleFlat],
      [],
      [SIGN.natural],
      [SIGN.flat],
      [SIGN.doubleSharp],
      [SIGN.doubleFlat],
      [],
      [SIGN.natural],
      [SIGN.flat],
      [SIGN.doubleSharp],
      [SIGN.flat],
      [],
      [],
      [],
      [SIGN.natural],
      [],
    ]);
  }
});

test("does not plan percussion or tones without a written pitch", () => {
  const voices = (tone: ReturnType<typeof note>) => [
    [notes("first-event", "0", quarter, { ...tone, note: "first" })],
    [space("0", quarter), notes("second-event", "1", quarter, { ...tone, note: "second" })],
  ];
  const drums = scoreWindow({ kind: "percussion" }, [
    {
      name: "drums",
      clef: "percussion",
      key: 0,
      bars: [voices({ ...drum("snare", "snare", 38), written: note("pitched", "F#5").written })],
    },
  ]);
  const unspelled = scoreWindow({ kind: "pitched" }, [
    { name: "guitar", clef: "treble", key: 0, bars: [voices(note("unspecified", null))] },
  ]);
  expect(plannedByName(drums)).toEqual({});
  expect(plannedByName(unspelled)).toEqual({});
});

function crossBarNaturals({
  tied = true,
  singleVoice = false,
  changeKey = false,
  clip = false,
  conflict = false,
  lateSharp = false,
  chain = false,
} = {}): ScoreWindow {
  const from = { ...note("origin", "F5", { string: 1, fret: 1 }), ...(tied && { tieTo: "early" }) };
  const to = {
    ...note("early", "F5", { string: 1, fret: 1 }),
    ...(tied && { tieFrom: "origin" }),
    ...(chain && { tieTo: "held" }),
  };
  const late = note("late", lateSharp ? "F#5" : "F5", { string: 1, fret: lateSharp ? 2 : 1 });
  const source = [...blank().slice(0, 3), notes("from", "3", quarter, from)];
  const downbeat = notes("early-event", "0", quarter, to);
  const attack = notes("late-event", "2", quarter, late);
  const follow = chain
    ? notes("held-event", "1", quarter, { ...note("held", "F5", { string: 1, fret: 1 }), tieFrom: "early" })
    : space("1", quarter);
  const target = singleVoice
    ? [[downbeat, follow, attack, space("3", quarter)]]
    : [
        [
          ...(conflict
            ? [
                notes("conflict-event", "0", quarter, note("sharper", "F#5", { string: 2, fret: 7 })),
                space("1", quarter),
              ]
            : [space("0", value("half"))]),
          attack,
          space("3", quarter),
        ],
        [downbeat, space("1", value("half")), space("3", quarter)],
      ];
  const bars = clip ? [target] : [singleVoice ? [source] : [blank(), source], target];
  const score = scoreWindow(GUITAR, [{ name: "guitar", clef: "trebleOctaveDown", key: 1, bars }], {
    first: clip ? 2 : 1,
    measureCount: 2,
  });
  if (!changeKey) return score;
  return {
    ...score,
    parts: score.parts.map((part) => ({
      ...part,
      staves: part.staves.map((staff) => ({
        ...staff,
        bars: staff.bars.map((bar) => (bar.measure === "m2" ? { ...bar, writtenKey: 2, explicitKey: true } : bar)),
      })),
    })),
  };
}

function expectTiePaths(layout: Layout, count: number) {
  for (const view of ["staff", "tab"] as const) {
    expect(
      layout.pieces.flatMap(({ svg }) => [...svg.matchAll(new RegExp(`<path data-tie="${view}"`, "g"))]),
    ).toHaveLength(count);
  }
}

const boundaryTones = ["origin", "early", "late"] as const;

test.each([false, true])(
  "omits a repeated tie sign in one system and restates it at the next attack (one voice: %s)",
  async (singleVoice) => {
    const layout = await render(crossBarNaturals({ singleVoice }));
    expect(linesOf(layout, "m2", "staff").top).toBe(linesOf(layout, "m1", "staff").top);
    expect(signsAtHeads(layout, boundaryTones, [SIGN.sharp])).toEqual([[SIGN.natural], [], [SIGN.natural]]);
    expectTiePaths(layout, 1);
    for (const view of ["staff", "tab"] as const) {
      for (const [note, event] of [
        ["origin", "from"],
        ["early", "early-event"],
        ["late", "late-event"],
      ] as const) {
        const { x, y } = middleOf(layout, note, view);
        expect(noteAt(layout.geometry, x, y)).toMatchObject({ note, event, view });
      }
    }
  },
);

test("a tied chain does not give its accidental to a later independent attack", async () => {
  const chained = await render(crossBarNaturals({ singleVoice: true, chain: true }));
  expect(signsAtHeads(chained, ["origin", "early", "held", "late"], [SIGN.sharp])).toEqual([
    [SIGN.natural],
    [],
    [],
    [SIGN.natural],
  ]);
  expectTiePaths(chained, 2);

  const keyPitch = await render(crossBarNaturals({ lateSharp: true }));
  expect(signsAtHeads(keyPitch, boundaryTones, [SIGN.sharp])).toEqual([[SIGN.natural], [], []]);
});

test("continues to show the natural at a wrap, on a clipped edge and after a key change", async () => {
  const wrapped = await render(crossBarNaturals(), 250);
  expect(linesOf(wrapped, "m2", "staff").top).toBeGreaterThan(linesOf(wrapped, "m1", "staff").top);
  expect(signsAtHeads(wrapped, boundaryTones, [SIGN.sharp, SIGN.sharp])).toEqual([[SIGN.natural], [SIGN.natural], []]);
  expectTiePaths(wrapped, 2);

  const clipped = await render(crossBarNaturals({ clip: true }));
  expect(signsAtHeads(clipped, ["early", "late"], [SIGN.sharp])).toEqual([[SIGN.natural], []]);
  expectTiePaths(clipped, 1);

  const changed = await render(crossBarNaturals({ changeKey: true }));
  expect(linesOf(changed, "m2", "staff").top).toBe(linesOf(changed, "m1", "staff").top);
  expect(signsNearHeads(changed, boundaryTones).byHead).toEqual([[SIGN.natural], [SIGN.natural], []]);
  expectTiePaths(changed, 1);
});

test("keeps independent attacks and both signs at a conflicting continuation", async () => {
  const independent = await render(crossBarNaturals({ tied: false }));
  expect(signsAtHeads(independent, boundaryTones, [SIGN.sharp])).toEqual([[SIGN.natural], [SIGN.natural], []]);
  expectTiePaths(independent, 0);

  const competing = await render(crossBarNaturals({ conflict: true }));
  const second = linesOf(competing, "m2", "staff");
  const firstHead = Math.min(middleOf(competing, "early", "staff").x, middleOf(competing, "sharper", "staff").x);
  expect(
    signsOf(competing)
      .filter(({ x, code }) => x > second.left && x < firstHead && accidentalCodes.includes(code))
      .map(({ code }) => code)
      .sort(),
  ).toEqual([SIGN.natural, SIGN.sharp]);
  expect(signsNearHeads(competing, ["late"]).byHead).toEqual([[SIGN.natural]]);
  expectTiePaths(competing, 1);
});

test("a delayed wide tie layout cannot replace the mounted wrap and its geometry", async () => {
  let release!: () => void;
  const hold = new Promise<void>((resolve) => {
    release = resolve;
  });
  const renderer = createAlphaTabRenderer();
  const host = { innerHTML: "" } as HTMLElement;
  const stage = new Stage(host, {
    async layout(request) {
      const result = await renderer.layout(request);
      if (request.width === 800) await hold;
      return result;
    },
    dispose: () => renderer.dispose(),
  });
  const score = crossBarNaturals();
  const stale = stage.show({ score, width: 800, scale: 1 });
  try {
    const current = await stage.show({ score, width: 250, scale: 1 });
    if (!current) throw new Error("Missing the latest wrapped layout.");
    const mounted = host.innerHTML;
    expectTiePaths(current.layout, 2);
    expect(signsAtHeads(current.layout, boundaryTones, [SIGN.sharp, SIGN.sharp])).toEqual([
      [SIGN.natural],
      [SIGN.natural],
      [],
    ]);
    release();
    expect(await stale).toBeNull();
    expect(stage.shown).toBe(current);
    expect(host.innerHTML).toBe(mounted);
  } finally {
    release();
    stage.dispose();
  }
});

const fault = vi.hoisted(() => ({ missingHelper: false, removed: 0, destroyed: 0 }));

vi.mock(import("@coderline/alphatab/core"), async (original) => {
  const core = await original();

  interface LocalFactory {
    readonly staffId: string;
    create(renderer: InstanceType<typeof core.rendering.ScoreRenderer>, bar: model.Bar): { accidentalHelper?: unknown };
  }
  interface LocalLayout {
    createEmptyStaffSystem(index: number): { allStaves: { _factory: LocalFactory }[] };
  }

  class ScoreRenderer extends core.rendering.ScoreRenderer {
    constructor(settings: Settings) {
      super(settings);
      if (!fault.missingHelper) return;
      const { layout } = this as unknown as { layout: LocalLayout };
      const createSystem = layout.createEmptyStaffSystem;
      layout.createEmptyStaffSystem = (index) => {
        const system = createSystem.call(layout, index);
        for (const staff of system.allStaves) {
          const factory = staff._factory;
          if (factory.staffId !== "score") continue;
          const local: LocalFactory = Object.create(factory);
          local.create = (renderer, bar) => {
            const body = factory.create(renderer, bar);
            delete body.accidentalHelper;
            fault.removed += 1;
            return body;
          };
          staff._factory = local;
        }
        return system;
      };
      this.destroy = () => {
        super.destroy();
        fault.destroyed += 1;
      };
    }
  }
  return { ...core, rendering: { ...core.rendering, ScoreRenderer } };
});

test("rejects a missing score helper, disposes that renderer and keeps the last usable stage", async () => {
  const host = { innerHTML: "" } as HTMLElement;
  const stage = new Stage(host, createAlphaTabRenderer());
  const score = staggered(1, "F5", "F5", 2);
  const input = structuredClone(score);
  const request = { score, width: 800, scale: 1 };
  const good = await stage.show(request);
  const before = host.innerHTML;
  fault.missingHelper = true;
  try {
    await expect(stage.show({ ...request, width: 700 })).rejects.toThrow(
      /alphaTab 1\.9\.0.*accidentalHelper\.applyAccidental/,
    );
  } finally {
    fault.missingHelper = false;
  }
  expect(fault.removed).toBe(1);
  expect(fault.destroyed).toBe(1);
  expect(stage.shown).toBe(good);
  expect(host.innerHTML).toBe(before);
  const after = await stage.show(request);
  expect(after?.layout).toEqual(good?.layout);
  expect(after?.generation).toBe(3);
  expect(score).toEqual(input);
  stage.dispose();
});

test("lays out an accidental and a technique head together in the same score bar", async () => {
  const stop = { string: 1, fret: 1 };
  const early = { ...note("early", "F5", stop), sounding: pitch("F4"), midi: 65, articulation: "ghost" as const };
  const marked = scoreWindow(GUITAR, [
    {
      name: "guitar",
      clef: "trebleOctaveDown",
      key: 1,
      bars: [
        [
          [space("0", value("half")), notes("late-event", "2", quarter, note("late", "F5", stop))],
          [notes("early-event", "0", quarter, early), space("1", value("half"))],
        ],
      ],
    },
  ]);
  const layout = await render(marked);
  expect(layout.pieces.some(({ svg }) => svg.includes("tl-head-"))).toBe(true);
  expect(signsAtHeads(layout, ["early", "late"], [SIGN.sharp])).toEqual([[SIGN.natural], []]);
});
