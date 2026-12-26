import { expect, test } from "vitest";
import type { Cell, Layout, NoteView, ScoreWindow, View } from "../src/contract.ts";
import { createAlphaTabRenderer, noteAt } from "../src/index.ts";
import { creditsOf, linesOf, middleOf, SIGN, signsOf, textsOf } from "./drawing.ts";
import { blank, drum, GUITAR, guitar, note, notes, pitch, scoreWindow, space, value } from "./scores.ts";

const source = { ...note("source", "F#5", { string: 1, fret: 2 }), sounding: pitch("F#4"), midi: 66 };
const target = { ...note("target", "F#5", { string: 2, fret: 7 }), sounding: pitch("F#4"), midi: 66 };
const quarter = value("quarter");
const views = ["staff", "tab"] as const;

function exercise(from: NoteView, to: NoteView): ScoreWindow {
  return guitar([notes("first", "0", quarter, from), notes("second", "1", quarter, to), space("2", value("half"))]);
}

async function render(score: ScoreWindow, width = 760, scale = 1): Promise<Layout> {
  const renderer = createAlphaTabRenderer();
  try {
    return await renderer.layout({ score, width, scale });
  } finally {
    renderer.dispose();
  }
}

function boxOf({ geometry }: Layout, note: string, view: View) {
  const found = geometry.notes.find((box) => box.note === note && box.view === view);
  if (!found) throw new Error(`No ${view} box for ${note}.`);
  return found.box;
}

function tiesOf({ pieces }: Layout, view: View) {
  const pattern = new RegExp(`<path data-tie="${view}" d="([^"]+)"`, "g");
  return pieces.flatMap(({ box, svg }) => [...svg.matchAll(pattern)].map(([, path = ""]) => ({ box, path })));
}

/** Parse the rendered SVG, including the origin of its system's piece. */
function curveOf({ box, path }: ReturnType<typeof tiesOf>[number]) {
  expect(path).toMatch(/^M[^C]+ C[^C]+ C[^C]+ Z$/);
  const coordinates = path.match(/-?\d+(?:\.\d+)?(?:e[+-]?\d+)?/g)?.map(Number) ?? [];
  expect(coordinates).toHaveLength(14);
  const point = (index: number) => ({
    x: box.x + Number(coordinates[index * 2]),
    y: box.y + Number(coordinates[index * 2 + 1]),
  });
  const from = point(0);
  const to = point(3);
  expect(from.x).toBeLessThan(point(1).x);
  expect(point(1).x).toBeLessThan(point(2).x);
  expect(point(2).x).toBeLessThan(to.x);
  expect(point(6)).toEqual(from);
  const near = (from.y + 3 * point(1).y + 3 * point(2).y + to.y) / 8;
  const far = (to.y + 3 * point(4).y + 3 * point(5).y + from.y) / 8;
  expect(Math.abs(near - (from.y + to.y) / 2)).toBeGreaterThan(0.5);
  expect(Math.abs(far - near)).toBeGreaterThan(0.2);
  const heights = Array.from({ length: 7 }, (_, index) => point(index).y);
  return { from, to, near, far, top: Math.min(...heights), bottom: Math.max(...heights) };
}

function expectEndHeight(layout: Layout, note: string, view: View, y: number) {
  const box = boxOf(layout, note, view);
  expect(y).toBeGreaterThan(box.y);
  expect(y).toBeLessThan(box.y + box.height);
}

function expectFingering(layout: Layout, tone: NoteView) {
  const tab = boxOf(layout, tone.note, "tab");
  const frets = textsOf(layout).filter(
    ({ x, y }) => Math.abs(x - tab.x) < 0.01 && y >= tab.y && y <= tab.y + tab.height,
  );
  expect(frets.map(({ text }) => text)).toEqual([String(tone.stop?.fret)]);
}

test("links two different fingerings on both views without changing either note", async () => {
  const plain = await render(exercise({ ...source, tieCandidate: target.note }, target));
  const tied = await render(exercise({ ...source, tieTo: target.note }, { ...target, tieFrom: source.note }));
  expect(tied.geometry).toEqual(plain.geometry);
  expect([tied.width, tied.height]).toEqual([plain.width, plain.height]);
  expect(tied.pieces.map(({ svg }) => svg.replace(/<path data-tie="[^"]*"[^>]+\/>/g, ""))).toEqual(
    plain.pieces.map(({ svg }) => svg),
  );
  expect(
    tied.pieces.flatMap(({ svg }) => [...svg.matchAll(/<path data-tie=[^>]+pointer-events="none"/g)]),
  ).toHaveLength(2);
  for (const layout of [plain, tied]) {
    for (const tone of [source, target]) {
      expectFingering(layout, tone);
      for (const view of views) {
        const { x, y } = middleOf(layout, tone.note, view);
        expect(noteAt(layout.geometry, x, y)).toMatchObject({ note: tone.note, view });
      }
    }
  }
  for (const view of views) {
    expect(tiesOf(plain, view)).toHaveLength(0);
    const ties = tiesOf(tied, view);
    expect(ties).toHaveLength(1);
    for (const tie of ties) {
      const { from, to } = curveOf(tie);
      const start = boxOf(tied, source.note, view);
      const end = boxOf(tied, target.note, view);
      expect(from.x).toBeGreaterThan(start.x + start.width);
      expect(to.x).toBeLessThan(end.x);
      expectEndHeight(tied, source.note, view, from.y);
      expectEndHeight(tied, target.note, view, to.y);
      if (view === "tab") expect(to.y - from.y).toBeCloseTo(linesOf(tied, "m1", view).gap);
      else expect(to.y).toBeCloseTo(from.y);
    }
  }
});

test("keeps the destination's enharmonic spelling and the printed frets in a compact bar", async () => {
  const respelled = { ...target, written: pitch("Gb5") };
  const score = exercise(source, respelled);
  const tied = exercise({ ...source, tieTo: target.note }, { ...respelled, tieFrom: source.note });
  const control = await render(score, 165);
  const layout = await render(tied, 165);
  expect(signsOf(layout)).toEqual(signsOf(control));
  expect(signsOf(layout).some(({ code }) => code === SIGN.flat)).toBe(true);
  expectFingering(layout, source);
  expectFingering(layout, respelled);
  for (const view of views) expect(tiesOf(layout, view).map(curveOf)).toHaveLength(1);
});

const unisons = [
  { ...note("open", "E5", { string: 1, fret: 0 }), sounding: pitch("E4"), midi: 64 },
  { ...note("fifth", "E5", { string: 2, fret: 5 }), sounding: pitch("E4"), midi: 64 },
];

function unisonScore(edges: readonly string[]): ScoreWindow {
  const first = unisons.map((tone) => (edges.includes(tone.note) ? { ...tone, tieTo: `${tone.note}-next` } : tone));
  const second = unisons.map((tone) => ({
    ...tone,
    note: `${tone.note}-next`,
    ...(edges.includes(tone.note) ? { tieFrom: tone.note } : {}),
  }));
  return guitar([
    notes("first", "0", quarter, ...first),
    notes("second", "1", quarter, ...second),
    space("2", value("half")),
  ]);
}

test.each([1, 1.75])("routes each unison tie to its own staff head and tablature fret at zoom %s", async (scale) => {
  const draw = (edges: readonly string[]) => render(unisonScore(edges), 760, scale);
  const both = await draw(["open", "fifth"]);
  const plain = await draw([]);
  const firstOnly = await draw(["open"]);
  const secondOnly = await draw(["fifth"]);
  expect(both.geometry).toEqual(plain.geometry);
  expect(middleOf(plain, "fifth", "staff").x).toBeLessThan(middleOf(plain, "open", "staff").x);
  for (const view of views) {
    expect(tiesOf(plain, view)).toHaveLength(0);
    const ties = tiesOf(both, view);
    expect(ties).toHaveLength(2);
    const [open, fifth] = [tiesOf(firstOnly, view), tiesOf(secondOnly, view)];
    expect(open).toHaveLength(1);
    expect(fifth).toHaveLength(1);
    expect(open).not.toEqual(fifth);
    expect(ties).toEqual(expect.arrayContaining([...open, ...fifth]));
    for (const [name, tie] of [
      ["open", open[0]],
      ["fifth", fifth[0]],
    ] as const) {
      if (!tie) throw new Error(`Missing ${name} tie in ${view}.`);
      const { from, to, top, bottom } = curveOf(tie);
      const a = boxOf(both, name, view);
      const b = boxOf(both, `${name}-next`, view);
      if (view === "staff") {
        expect(from.x).toBeCloseTo(a.x + a.width / 2);
        expect(to.x).toBeCloseTo(b.x + b.width / 2);
        for (const { box } of both.geometry.notes.filter((note) => note.view === view)) {
          if (name === "fifth") expect(bottom).toBeLessThan(box.y);
          else expect(top).toBeGreaterThan(box.y + box.height);
        }
      } else {
        expect(from.x).toBeGreaterThan(a.x + a.width);
        expect(to.x).toBeLessThan(b.x);
        expectEndHeight(both, name, view, from.y);
        expectEndHeight(both, `${name}-next`, view, to.y);
      }
    }
    for (const tone of unisons) {
      const next = { ...tone, note: `${tone.note}-next` };
      for (const endpoint of [tone, next]) {
        const { x, y } = middleOf(both, endpoint.note, view);
        expect(noteAt(both.geometry, x, y)).toMatchObject({ note: endpoint.note, view });
        if (view === "tab") expectFingering(both, endpoint);
      }
    }
  }
});

const beforeBreak = [
  space("0", value("half")),
  space("2", quarter),
  notes("first", "3", quarter, { ...source, tieTo: target.note }),
];
const afterBreak = [notes("second", "0", quarter, { ...target, tieFrom: source.note }), space("1", value("half", 1))];
function windowOf(first: number, ...bars: Cell[][]): ScoreWindow {
  return scoreWindow(
    GUITAR,
    [{ name: "guitar", clef: "trebleOctaveDown", key: 1, bars: bars.map((cells) => [cells]) }],
    { first, measureCount: 40 },
  );
}

function expectHalves(toRight: Layout, toLeft: Layout) {
  for (const view of views) {
    const outgoing = tiesOf(toRight, view);
    const incoming = tiesOf(toLeft, view);
    const firstLine = linesOf(toRight, "m16", view);
    const secondLine = linesOf(toLeft, "m17", view);
    const sourceBox = boxOf(toRight, source.note, view);
    const targetBox = boxOf(toLeft, target.note, view);
    const [right, left] = toRight === toLeft ? outgoing : [outgoing[0], incoming[0]];
    if (!right || !left) throw new Error(`Missing one of the ${view} continuations.`);
    const out = curveOf(right);
    const into = curveOf(left);
    expect(out.from.x).toBeGreaterThan(sourceBox.x + sourceBox.width);
    expect(out.to.x).toBeLessThanOrEqual(firstLine.right);
    expectEndHeight(toRight, source.note, view, out.from.y);
    expectEndHeight(toRight, source.note, view, out.to.y);
    expect(into.from.x).toBeGreaterThanOrEqual(secondLine.left);
    expect(into.to.x).toBeLessThan(targetBox.x);
    expectEndHeight(toLeft, target.note, view, into.from.y);
    expectEndHeight(toLeft, target.note, view, into.to.y);
  }
}

/** Locate the two fragments by their attachment to opposite ends of real notes. */
function expectLocalHalves(layout: Layout, fromMeasure: string, toMeasure: string) {
  for (const view of views) {
    const arcs = tiesOf(layout, view).map(curveOf);
    expect(arcs).toHaveLength(2);
    const sourceBox = boxOf(layout, source.note, view);
    const targetBox = boxOf(layout, target.note, view);
    const sourceLine = linesOf(layout, fromMeasure, view);
    const targetLine = linesOf(layout, toMeasure, view);
    const outgoing = arcs.find(
      ({ from, to }) =>
        from.x > sourceBox.x + sourceBox.width &&
        to.x <= sourceLine.right &&
        from.y > sourceBox.y &&
        from.y < sourceBox.y + sourceBox.height,
    );
    const incoming = arcs.find(
      ({ from, to }) =>
        from.x >= targetLine.left && to.x < targetBox.x && to.y > targetBox.y && to.y < targetBox.y + targetBox.height,
    );
    if (!outgoing || !incoming) throw new Error(`Missing one of the local ${view} fragments.`);
    expect(outgoing).not.toBe(incoming);
    expect(outgoing.to.x - outgoing.from.x).toBeLessThan(3 * sourceLine.gap);
    expect(incoming.to.x - incoming.from.x).toBeLessThan(3 * targetLine.gap);
    expectEndHeight(layout, source.note, view, outgoing.to.y);
    expectEndHeight(layout, target.note, view, incoming.from.y);
  }
}

test("shows both ends of a written-backward tie in a repeated bar", async () => {
  const half = value("half");
  const earlier = notes("early", "0", half, target);
  const later = notes("late", "2", half, source);
  const control = await render({ ...windowOf(16, [earlier, later]), tieEditingUnavailable: true });
  const forward = await render({
    ...windowOf(16, [
      notes("early", "0", half, { ...target, tieTo: source.note }),
      notes("late", "2", half, { ...source, tieFrom: target.note }),
    ]),
    tieEditingUnavailable: true,
  });
  const backward = await render({
    ...windowOf(16, [
      notes("early", "0", half, { ...target, tieFrom: source.note }),
      notes("late", "2", half, { ...source, tieTo: target.note }),
    ]),
    tieEditingUnavailable: true,
  });
  expect(backward.geometry).toEqual(control.geometry);
  expect(creditsOf(backward)).toEqual(creditsOf(control));
  expect(creditsOf(control)).toHaveLength(1);
  expect(
    backward.pieces.flatMap(({ svg }) => [...svg.matchAll(/<path data-tie=[^>]+pointer-events="none"/g)]),
  ).toHaveLength(4);
  for (const tone of [source, target]) expectFingering(backward, tone);
  for (const view of views) {
    expect(tiesOf(control, view)).toHaveLength(0);
    expect(tiesOf(forward, view).map(curveOf)).toHaveLength(1);
    expect(tiesOf(backward, view).map(curveOf)).toHaveLength(2);
  }
  expectLocalHalves(backward, "m16", "m16");
});

test("keeps backward fragments on their own systems", async () => {
  const wrapped = await render({ ...windowOf(16, afterBreak, beforeBreak), tieEditingUnavailable: true }, 200);
  for (const view of views) {
    expect(linesOf(wrapped, "m16", view).top).toBeLessThan(linesOf(wrapped, "m17", view).top);
  }
  expectLocalHalves(wrapped, "m17", "m16");
});

test("breaks a forward jump around an unrelated written bar on the same system", async () => {
  const unrelated = note("other", "E5", { string: 1, fret: 0 });
  const bar = [notes("other-event", "0", value("whole"), unrelated)];
  const jumped = await render({ ...windowOf(16, beforeBreak, bar, afterBreak), tieEditingUnavailable: true });
  for (const view of views) {
    expect(linesOf(jumped, "m16", view).top).toEqual(linesOf(jumped, "m18", view).top);
  }
  expectLocalHalves(jumped, "m16", "m18");
});

test("shows remote endpoints from an interior written bar in a clipped nonlinear form", async () => {
  const half = value("half");
  const interior = [
    notes("early", "0", half, { ...target, tieFrom: "outside-source" }),
    notes("late", "2", half, { ...source, tieTo: "outside-target" }),
  ];
  const score = windowOf(16, blank(), interior, blank());
  const linear = await render(score);
  const nonlinear = await render({ ...score, tieEditingUnavailable: true });
  for (const view of views) expect(tiesOf(linear, view)).toHaveLength(0);
  expect(nonlinear.geometry).toEqual(linear.geometry);
  expectLocalHalves(nonlinear, "m17", "m17");
});

test("ignores a nonreciprocal endpoint that is present in a nonlinear projection", async () => {
  const oneWay = [
    notes("first", "0", quarter, { ...source, tieTo: target.note }),
    notes("second", "1", quarter, target),
    space("2", value("half")),
  ];
  const layout = await render({ ...windowOf(16, oneWay), tieEditingUnavailable: true });
  for (const view of views) expect(tiesOf(layout, view)).toHaveLength(0);
});

test("keeps visible peers in separate voices on a nonlinear projection", async () => {
  const one = [notes("one", "0", quarter, { ...source, tieTo: target.note }), space("1", value("half", 1))];
  const two = [
    space("0", quarter),
    notes("two", "1", quarter, { ...target, tieFrom: source.note }),
    space("2", value("half")),
  ];
  const score = scoreWindow(GUITAR, [{ name: "guitar", clef: "trebleOctaveDown", key: 1, bars: [[one, two]] }], {
    first: 16,
    measureCount: 40,
  });
  const layout = await render({ ...score, tieEditingUnavailable: true });
  for (const view of views) expect(tiesOf(layout, view)).toHaveLength(0);
});

test("keeps a wrapped continuation in its own system and a clipped one in its own window", async () => {
  const wide = await render(windowOf(16, beforeBreak, afterBreak));
  const wrapped = await render(windowOf(16, beforeBreak, afterBreak), 200);
  const outgoing = await render(windowOf(16, beforeBreak));
  const incoming = await render(windowOf(17, afterBreak));
  for (const view of views) {
    expect(linesOf(wide, "m16", view).top).toBe(linesOf(wide, "m17", view).top);
    expect(linesOf(wrapped, "m16", view).top).toBeLessThan(linesOf(wrapped, "m17", view).top);
    expect(tiesOf(wide, view)).toHaveLength(1);
    expect(tiesOf(wrapped, view)).toHaveLength(2);
    expect(tiesOf(outgoing, view)).toHaveLength(1);
    expect(tiesOf(incoming, view)).toHaveLength(1);
  }
  expectHalves(wrapped, wrapped);
  expectHalves(outgoing, incoming);
  const four = signsOf(incoming).find(({ code }) => code === SIGN.four);
  expect(four).toBeDefined();
  for (const curve of tiesOf(incoming, "staff").map(curveOf)) {
    expect(curve.from.x).toBeGreaterThan((four?.x ?? Infinity) + linesOf(incoming, "m17", "staff").gap);
  }
  expectFingering(wrapped, source);
  expectFingering(wrapped, target);
});

test.each([1, 1.75])("keeps a three-note chain and separated chord tones at zoom %s on nine strings", async (scale) => {
  const low = { ...note("low", "Db2", { string: 9, fret: 0 }), sounding: pitch("Db1"), midi: 25 };
  const lowTarget = { ...low, note: "low-target" };
  const middle = { ...note("middle", "B4", { string: 2, fret: 0 }), sounding: pitch("B3"), midi: 59 };
  const middleTarget = { ...middle, note: "middle-target" };
  const tail = { ...source, note: "tail" };
  const score = scoreWindow(
    {
      ...GUITAR,
      strings: [
        ...GUITAR.strings,
        { string: 7, open: pitch("B1"), midi: 35 },
        { string: 8, open: pitch("Gb1"), midi: 30 },
        { string: 9, open: pitch("Db1"), midi: 25 },
      ],
    },
    [
      {
        name: "guitar",
        clef: "trebleOctaveDown",
        key: 1,
        bars: [
          [
            [
              notes("first", "0", quarter, { ...source, tieTo: target.note }, middle, {
                ...low,
                tieTo: lowTarget.note,
              }),
              notes(
                "second",
                "1",
                quarter,
                { ...target, tieFrom: source.note, tieTo: tail.note },
                { ...lowTarget, tieFrom: low.note },
              ),
              notes("third", "2", quarter, { ...tail, tieFrom: target.note }, middleTarget),
              space("3", quarter),
            ],
          ],
        ],
      },
    ],
  );
  const layout = await render(score, 760, scale);
  expect(linesOf(layout, "m1", "tab").count).toBe(9);
  expect(signsOf(layout).some(({ code }) => code === SIGN.flat)).toBe(true);
  for (const tone of [source, target, tail, low, lowTarget, middle, middleTarget]) expectFingering(layout, tone);

  for (const view of views) {
    for (const tone of [source, target, tail, low, lowTarget, middle, middleTarget]) {
      const { x, y } = middleOf(layout, tone.note, view);
      expect(noteAt(layout.geometry, x, y)).toMatchObject({ note: tone.note, view });
    }
    const ties = tiesOf(layout, view).map(curveOf);
    expect(ties).toHaveLength(3);
    for (const [start, end] of [
      [source, target],
      [target, tail],
      [low, lowTarget],
    ] as const) {
      const a = boxOf(layout, start.note, view);
      const b = boxOf(layout, end.note, view);
      const arc = ties.find(
        ({ from, to }) =>
          from.x > a.x + a.width &&
          to.x < b.x &&
          from.y > a.y &&
          from.y < a.y + a.height &&
          to.y > b.y &&
          to.y < b.y + b.height,
      );
      expect(arc, `${start.note} to ${end.note} on ${view}`).toBeDefined();
      if (!arc) continue;
      const gap = linesOf(layout, "m1", view).gap;
      expect(Math.abs(arc.from.y - (a.y + a.height / 2)) / gap).toBeCloseTo(0.28);
      expect(Math.abs(arc.far - arc.near) / gap).toBeCloseTo(0.1725);
      if (view === "staff") expect(arc.far).toBeLessThan(linesOf(layout, "m1", "tab").top);
    }
  }
});

test("engraves a pitched edge only on its staff and leaves percussion alone", async () => {
  const tied = exercise({ ...source, tieTo: target.note, stop: null }, { ...target, tieFrom: source.note, stop: null });
  const pitched = await render({
    ...tied,
    tieEditingUnavailable: true,
    parts: tied.parts.map((part) => ({ ...part, instrument: { kind: "pitched" } })),
  });
  expect(tiesOf(pitched, "staff").map(curveOf)).toHaveLength(1);
  expect(tiesOf(pitched, "tab")).toHaveLength(0);

  const drums = await render(
    scoreWindow({ kind: "percussion" }, [
      {
        name: "drums",
        clef: "percussion",
        key: 0,
        bars: [
          [
            [
              notes("first", "0", quarter, { ...drum("kick", "Kick", 36), tieTo: "next" }),
              notes("second", "1", quarter, { ...drum("next", "Kick", 36), tieFrom: "kick" }),
              space("2", value("half")),
            ],
          ],
        ],
      },
    ]),
  );
  expect(tiesOf(drums, "staff")).toHaveLength(0);
  expect(tiesOf(drums, "tab")).toHaveLength(0);
});

test("does not join edges between staves or mistake them for clipped edges", async () => {
  const layout = await render(
    scoreWindow(
      GUITAR,
      [
        { name: "guitar", clef: "trebleOctaveDown", key: 1, bars: [[beforeBreak]] },
        { name: "other", clef: "trebleOctaveDown", key: 1, bars: [[afterBreak]] },
      ],
      { first: 16, measureCount: 40 },
    ),
  );
  for (const view of views) expect(tiesOf(layout, view)).toHaveLength(0);
});
