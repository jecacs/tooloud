import { expect, test } from "vitest";
import {
  type Cell,
  createAlphaTabRenderer,
  type Layout,
  type NoteView,
  type RepeatSection,
  type ScoreWindow,
  type TransitionKind,
  type View,
  validScoreTransitions,
} from "../src/index.ts";
import { linesOf } from "./drawing.ts";
import { GUITAR, note, notes, pitch, scoreWindow, space, value } from "./scores.ts";

const views = ["staff", "tab"] as const;
const quarter = value("quarter");
const from = { ...note("source", "E5", { string: 1, fret: 0 }), sounding: pitch("E4"), midi: 64 };
const to = { ...note("target", "G5", { string: 1, fret: 3 }), sounding: pitch("G4"), midi: 67 };
const outgoing = (clipped: boolean, kind: TransitionKind = "shiftSlide"): NoteView => ({
  ...from,
  transitionTo: { note: to.note, kind, ...(clipped && { ascending: true }) },
});
const incoming = (clipped: boolean, kind: TransitionKind = "shiftSlide"): NoteView => ({
  ...to,
  transitionFrom: { note: from.note, kind, ...(clipped && { ascending: true }) },
});
const sourceBar = (tone: NoteView) => [space("0", value("half", 1)), notes("attack", "3", quarter, tone)];
const targetBar = (tone: NoteView) => [notes("arrival", "0", quarter, tone), space("1", value("half", 1))];

function cross(bars: readonly Cell[][], first = 16, measureCount = 18) {
  const score = scoreWindow(GUITAR, [{ name: "guitar", clef: "treble", key: 0, bars: bars.map((cells) => [cells]) }], {
    first,
    measureCount,
  });
  return {
    ...score,
    measures: score.measures.map((bar) => (bar.number === first ? { ...bar, actualLength: "4" } : bar)),
  };
}

async function render(score: ScoreWindow, width: number) {
  const renderer = createAlphaTabRenderer();
  try {
    return await renderer.layout({ score, width, scale: 1 });
  } finally {
    renderer.dispose();
  }
}

function strokes({ pieces }: Layout, view: View) {
  const pattern = new RegExp(
    `<g data-transition="shiftSlide" data-view="${view}"[^>]*><path d="M([^ ]+) ([^ ]+) L([^ ]+) ([^ ]+)`,
    "g",
  );
  return pieces.flatMap(({ box, svg }) =>
    [...svg.matchAll(pattern)].map(([, x, y, endX, endY]) => ({
      from: { x: box.x + Number(x), y: box.y + Number(y) },
      to: { x: box.x + Number(endX), y: box.y + Number(endY) },
    })),
  );
}

test("connects on the same system and puts both wrapped continuations next to their actual endpoint", async () => {
  const score = cross([sourceBar(outgoing(false)), targetBar(incoming(false))]);
  const wide = await render(score, 760);
  const wrapped = await render(score, 200);
  for (const view of views) {
    const source = wide.geometry.notes.find(({ note, view: own }) => note === from.note && own === view)?.box;
    const target = wide.geometry.notes.find(({ note, view: own }) => note === to.note && own === view)?.box;
    const [full] = strokes(wide, view);
    if (!full || !source || !target) throw new Error(`Missing the full ${view} link.`);
    expect(strokes(wide, view)).toHaveLength(1);
    expect(full.from.x).toBeGreaterThan(source.x + source.width);
    expect(full.to.x).toBeLessThan(target.x);
    expect(full.to.y).toBeLessThan(full.from.y);

    const [first, second] = strokes(wrapped, view);
    if (!first || !second) throw new Error(`Missing wrapped ${view} continuations.`);
    expect(strokes(wrapped, view)).toHaveLength(2);
    const left = linesOf(wrapped, "m16", view);
    const right = linesOf(wrapped, "m17", view);
    expect(first.to.x).toBeLessThanOrEqual(left.right);
    expect(second.from.x).toBeGreaterThan(right.left);
    expect(first.to.y).toBeLessThan(second.from.y);
    for (const line of [first, second]) expect(line.to.y).toBeLessThan(line.from.y);
  }
});

test("draws only the anchored side of a genuine clipped edge, with the original hit boxes", async () => {
  const left = await render(cross([sourceBar(outgoing(true))]), 460);
  const right = await render(cross([targetBar(incoming(true))], 17), 460);
  const plainLeft = await render(cross([sourceBar(from)]), 460);
  const plainRight = await render(cross([targetBar(to)], 17), 460);
  const interior = await render(cross([sourceBar(outgoing(true)), targetBar(to)]), 460);
  const noEvidence = await render(cross([sourceBar(outgoing(false))]), 460);
  for (const view of views) {
    expect(strokes(left, view)).toHaveLength(1);
    expect(strokes(right, view)).toHaveLength(1);
    expect(strokes(interior, view)).toHaveLength(0);
    expect(strokes(noEvidence, view)).toHaveLength(0);
  }
  expect(left.geometry.notes).toEqual(plainLeft.geometry.notes);
  expect(right.geometry.notes).toEqual(plainRight.geometry.notes);
});

test("keeps legitimate links and offers independently of the repeat editor's availability", async () => {
  const form = { tieEditingUnavailable: true, nonlinearForm: "repeat" } as const;
  const source = { ...outgoing(false), transitionCandidate: { note: to.note, ascending: true } };
  const base = cross([sourceBar(source), targetBar(incoming(false))]);
  const repeatSections = [{ kind: "counted", start: 16, end: 17, times: 3 }] as const;
  const contained = { ...base, ...form, repeatSections };
  const clipped = { ...cross([sourceBar(outgoing(true))]), ...form, repeatSections };
  const pitched = scoreWindow(
    { kind: "pitched" },
    [{ name: "bass", clef: "bass", key: 0, bars: [[[space("0", value("whole"))]], [[space("0", value("whole"))]]] }],
    { first: 16, measureCount: 18 },
  ).parts[0];
  if (!pitched) throw new Error("Missing parallel pitched part.");
  const mixed = { ...contained, parts: [...contained.parts, { ...pitched, part: "bass" }] };
  expect(validScoreTransitions(contained)).toBe(true);
  expect(validScoreTransitions({ ...contained, repeatEditing: true })).toBe(true);
  expect(validScoreTransitions(clipped)).toBe(true);
  expect(validScoreTransitions({ ...base, ...form })).toBe(true);
  expect(validScoreTransitions(mixed)).toBe(true);
  const layout = await render(mixed, 760);
  for (const view of views) expect(strokes(layout, view)).toHaveLength(1);

  expect(validScoreTransitions({ ...base, tieEditingUnavailable: true, nonlinearForm: "other" })).toBe(false);
  expect(validScoreTransitions({ ...base, nonlinearForm: "other" })).toBe(false);
  expect(validScoreTransitions({ ...base, tieEditingUnavailable: true })).toBe(false);
  expect(validScoreTransitions({ ...contained, repeatSections: [] })).toBe(false);
  expect(validScoreTransitions({ ...cross([sourceBar(source), targetBar(to)]), ...form })).toBe(false);
  expect(validScoreTransitions({ ...cross([sourceBar(outgoing(true)), targetBar(to)]), ...form })).toBe(false);
});

const endings = { kind: "alternate", start: 14, first: 15, second: 18, last: 21 } as const;
const counted = { kind: "counted", start: 14, end: 18, times: 3 } as const;

function markedWindow(bars: readonly Cell[][], first: number, section: RepeatSection): ScoreWindow {
  const end = section.kind === "counted" ? section.end : section.last;
  const intersects = section.start <= first + bars.length - 1 && end >= first;
  return {
    ...cross(bars, first, 24),
    nonlinearForm: "repeat",
    tieEditingUnavailable: true,
    ...(intersects && { repeatSections: [section] }),
  };
}

test.each([
  {
    label: "body to first ending in the 1, 2, 1, 3 example",
    left: 1,
    section: { kind: "alternate", start: 1, first: 2, second: 3, last: 3 },
    pair: false,
    outgoing: false,
    incoming: false,
  },
  { label: "first to second ending", left: 17, section: endings, pair: false, outgoing: false, incoming: false },
  { label: "entry into a repeat", left: 13, section: counted, pair: false, outgoing: true, incoming: false },
  { label: "exit from a counted repeat", left: 18, section: counted, pair: false, outgoing: false, incoming: true },
  { label: "inside a counted repeat", left: 16, section: counted, pair: true, outgoing: true, incoming: true },
  { label: "inside the first ending", left: 16, section: endings, pair: true, outgoing: true, incoming: true },
  { label: "inside the second ending", left: 19, section: endings, pair: true, outgoing: true, incoming: true },
  { label: "second ending to an ordinary bar", left: 21, section: endings, pair: true, outgoing: true, incoming: true },
  {
    label: "ordinary bars off-page from repeats",
    left: 5,
    section: endings,
    pair: true,
    outgoing: true,
    incoming: true,
  },
] satisfies readonly {
  label: string;
  left: number;
  section: RepeatSection;
  pair: boolean;
  outgoing: boolean;
  incoming: boolean;
}[])("validates $label using the repeat seams known to each window", (example) => {
  const { left, section } = example;
  const offer = { note: to.note, ascending: true } as const;
  const pair = [sourceBar(outgoing(false, "hammerOn")), targetBar(incoming(false, "hammerOn"))];
  const visibleOffer = [sourceBar({ ...from, transitionCandidate: offer }), targetBar(to)];
  const hiddenOffer = sourceBar({ ...from, transitionCandidate: { ...offer, clipped: true } });

  expect({
    pair: validScoreTransitions(markedWindow(pair, left, section)),
    offer: validScoreTransitions(markedWindow(visibleOffer, left, section)),
    outgoing: validScoreTransitions(markedWindow([sourceBar(outgoing(true, "hammerOn"))], left, section)),
    outgoingOffer: validScoreTransitions(markedWindow([hiddenOffer], left, section)),
    incoming: validScoreTransitions(markedWindow([targetBar(incoming(true, "hammerOn"))], left + 1, section)),
  }).toEqual({
    pair: example.pair,
    offer: example.pair,
    outgoing: example.outgoing,
    outgoingOffer: example.outgoing,
    incoming: example.incoming,
  });
});

test("accepts a Hammer-on within an ending that has a blocked entry and exit", () => {
  const section = { kind: "alternate", start: 14, first: 15, second: 16, last: 17 } as const;
  const bar = [
    notes("attack", "0", quarter, outgoing(false, "hammerOn")),
    notes("arrival", "1", value("half", 1), incoming(false, "hammerOn")),
  ];
  expect(validScoreTransitions(markedWindow([bar], 15, section))).toBe(true);
});
