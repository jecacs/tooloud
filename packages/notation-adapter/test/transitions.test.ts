import { expect, test } from "vitest";
import { type Cell, createAlphaTabRenderer, type Layout, type NoteView, type View } from "../src/index.ts";
import { linesOf } from "./drawing.ts";
import { GUITAR, note, notes, pitch, scoreWindow, space, value } from "./scores.ts";

const views = ["staff", "tab"] as const;
const quarter = value("quarter");
const from = { ...note("source", "E5", { string: 1, fret: 0 }), sounding: pitch("E4"), midi: 64 };
const to = { ...note("target", "G5", { string: 1, fret: 3 }), sounding: pitch("G4"), midi: 67 };
const outgoing = (clipped: boolean): NoteView => ({
  ...from,
  transitionTo: { note: to.note, kind: "shiftSlide", ...(clipped && { ascending: true }) },
});
const incoming = (clipped: boolean): NoteView => ({
  ...to,
  transitionFrom: { note: from.note, kind: "shiftSlide", ...(clipped && { ascending: true }) },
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
    measures: score.measures.map((bar) => (bar.number === 16 ? { ...bar, actualLength: "4" } : bar)),
  };
}

async function render(score: ReturnType<typeof cross>, width: number) {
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
