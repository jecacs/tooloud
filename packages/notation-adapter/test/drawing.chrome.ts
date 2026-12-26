import { fileURLToPath } from "node:url";
import { type Browser, chromium, type Page } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import { afterAll, beforeAll, describe, expect, test } from "vitest";
import type { Box, FrettedArticulation, Layout, NoteView, ScoreWindow } from "../src/contract.ts";
import { noteAt } from "../src/index.ts";
import type {} from "./chrome/page.ts";
import { alternating, blank, drum, GUITAR, guitar, note, notes, rest, scoreWindow, space, value } from "./scores.ts";

let server: ViteDevServer;
let browser: Browser;
let page: Page;

beforeAll(async () => {
  server = await createServer({
    configFile: false,
    root: fileURLToPath(new URL("./chrome", import.meta.url)),
    server: { port: 5400, strictPort: false },
    logLevel: "error",
  });
  await server.listen();
  browser = await chromium.launch({ channel: "chrome" });
  page = await browser.newPage({ deviceScaleFactor: 2 });
  await page.goto(server.resolvedUrls?.local[0] ?? "");
  await page.waitForFunction(() => window.lab);
});
afterAll(async () => {
  await browser?.close();
  await server?.close();
});

const [eighth, quarter, half, whole] = [value("eighth"), value("quarter"), value("half"), value("whole")];
const fretted = (name: string, written: string, string: number, fret: number) => note(name, written, { string, fret });

/** The cases in which alphaTab moves heads and numbers around. */
const SCORES: Record<string, ScoreWindow> = {
  "a guitar": guitar(
    [
      notes(
        "open chord",
        "0",
        quarter,
        fretted("G5", "G5", 1, 3),
        fretted("B4", "B4", 2, 0),
        fretted("G4", "G4", 3, 0),
        fretted("D4", "D4", 4, 0),
        fretted("B3", "B3", 5, 2),
        fretted("G3", "G3", 6, 3),
      ),
      notes("second", "1", eighth, fretted("A4", "A4", 3, 2), fretted("B4 again", "B4", 2, 0)),
      notes("sharp", "3/2", eighth, fretted("E#5", "E#5", 1, 1)),
      notes("wide and narrow", "2", quarter, fretted("F5", "F5", 1, 13), fretted("Bb4", "Bb4", 2, 0)),
      rest("rest", "3", quarter),
    ],
    [notes("whole", "0", whole, fretted("E4", "E4", 4, 2))],
    [
      notes("dotted", "0", value("quarter", 1), fretted("D5", "D5", 1, 10), fretted("E5", "E5", 2, 12)),
      space("2", half),
    ],
  ),
  "two voices on a guitar": scoreWindow(GUITAR, [
    {
      name: "guitar",
      clef: "trebleOctaveDown",
      key: 1,
      bars: [
        [
          [
            notes("a", "0", quarter, fretted("up", "B4", 2, 0)),
            notes("b", "1", quarter, fretted("alone", "G5", 1, 3)),
            space("2", half),
          ],
          [notes("c", "0", half, fretted("down", "A4", 3, 2)), notes("d", "2", half, fretted("low", "G3", 6, 3))],
        ],
        [
          [notes("e", "0", half, fretted("D5", "D5", 2, 3), fretted("E5", "E5", 1, 0)), space("2", half)],
          [notes("f", "0", half, fretted("C5", "C5", 3, 5), fretted("D5 below", "D5", 4, 12)), space("2", half)],
        ],
      ],
    },
  ]),
  "notes that share a string": scoreWindow(GUITAR, [
    {
      name: "guitar",
      clef: "trebleOctaveDown",
      key: 1,
      bars: [
        [
          [
            notes(
              "pair",
              "0",
              eighth,
              fretted("moved", "E5", 2, 5),
              fretted("there", "B4", 2, 0),
              fretted("G4", "G4", 3, 0),
            ),
            notes("next", "1/2", eighth, fretted("after the pair", "C5", 2, 1)),
            notes("wide", "1", quarter, fretted("E6", "E6", 1, 12), fretted("F#6", "F#6", 1, 14)),
            notes(
              "three",
              "2",
              half,
              fretted("one", "B4", 2, 0),
              fretted("two", "D5", 2, 3),
              fretted("ten", "A5", 2, 10),
            ),
          ],
        ],
        [
          [notes("up", "0", quarter, fretted("high", "E5", 2, 5)), space("1", quarter), space("2", half)],
          [notes("down", "0", whole, fretted("low", "B4", 2, 0))],
        ],
      ],
    },
  ]),
  "a piano": scoreWindow({ kind: "pitched" }, [
    {
      name: "right",
      clef: "treble",
      key: -1,
      bars: [[[notes("a", "0", half, note("Bb4", "Bb4"), note("C5", "C5")), space("2", half)]]],
    },
    { name: "left", clef: "bass", key: -1, bars: [[[notes("b", "0", whole, note("B2", "B2"), note("G3", "G3"))]]] },
  ]),
  percussion: scoreWindow({ kind: "percussion" }, [
    {
      name: "drums",
      clef: "percussion",
      key: 0,
      bars: [
        [
          [
            notes("a", "0", quarter, drum("kick", "Kick", 36), drum("hat", "Hi-hat", 42)),
            notes("b", "1", quarter, drum("snare", "Snare", 38)),
            notes("c", "2", half, drum("other", "Thunder sheet", null)),
          ],
        ],
      ],
    },
  ]),
  "a clarinet": scoreWindow({ kind: "pitched" }, [
    {
      name: "clarinet",
      clef: "treble",
      key: 2,
      bars: [[[notes("a", "0", quarter, note("F#4", "F#4")), rest("b", "1", quarter), space("2", half)]]],
    },
  ]),
};

/** How far each edge of the ink lies inside of the box. */
const inside = (box: Box, ink: Box) => ({
  left: ink.x - box.x,
  right: box.x + box.width - ink.x - ink.width,
  top: ink.y - box.y,
  bottom: box.y + box.height - ink.y - ink.height,
});

const meets = (one: Box, other: Box) =>
  one.x < other.x + other.width &&
  other.x < one.x + one.width &&
  one.y < other.y + other.height &&
  other.y < one.y + one.height;

/** The original tones, by their names. */
const notesOf = ({ parts }: ScoreWindow): Map<string, NoteView> => {
  const cells = parts.flatMap(({ staves }) =>
    staves.flatMap(({ bars }) => bars.flatMap(({ voices }) => voices.flatMap(({ cells }) => cells))),
  );
  const tones = cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : []));
  return new Map(tones.map((tone) => [tone.note, tone]));
};

/** Shows a score and photographs each head and each fret number on its own. */
async function paint(score: ScoreWindow, scale: number, width = 980 * scale) {
  const show = ([score, width, scale]: readonly [ScoreWindow, number, number]) => window.lab.show(score, width, scale);
  const layout = await page.evaluate(show, [score, width, scale] as const);
  await page.setViewportSize({ width: Math.ceil(layout.width), height: Math.ceil(layout.height) });
  const reach = 22 * scale;
  const groups = await page.evaluate((reach) => window.lab.group(reach), reach);
  const painted: { text: string; box: Box }[] = [];
  for (let index = 0; index < groups; index++) {
    await page.evaluate((index) => window.lab.reveal(index), index);
    const png = (await page.screenshot()).toString("base64");
    const find = ([index, reach, png]: readonly [number, number, string]) => window.lab.ink(index, reach, png);
    painted.push(...(await page.evaluate(find, [index, reach, png] as const)));
  }
  return { layout, painted };
}

/** Compares every box with the ink of its note, and leaves no ink without a box. */
function expectInkInBoxes(score: ScoreWindow, layout: Layout, painted: { text: string; box: Box }[], scale: number) {
  const tones = notesOf(score);
  const unused = new Set(painted);
  for (const { note, event, view, box } of layout.geometry.notes) {
    const tone = tones.get(note);
    const distance = ({ box: ink }: { box: Box }) =>
      Math.hypot(ink.x + ink.width / 2 - box.x - box.width / 2, ink.y + ink.height / 2 - box.y - box.height / 2);
    const [nearest] = [...unused].sort((a, b) => distance(a) - distance(b));
    if (!nearest) throw new Error(`Nothing is painted for ${note} in the ${view}.`);
    unused.delete(nearest);
    const margins = inside(box, nearest.box);
    const { left, right, top, bottom } = margins;
    const where = `${note} in the ${view}`;
    if (view === "staff") {
      // A head fills its box. One pixel of the screenshot is half a pixel here.
      for (const edge of [left, right, top, bottom]) expect(Math.abs(edge), where).toBeLessThan(0.6);
      if (tone?.articulation === "dead") expect(nearest.text, where).toBe("\uE0AA");
    } else {
      // A label has air around it. alphaTab paints it a little above its line.
      expect(nearest.text, where).toBe(tone?.articulation === "dead" ? "x" : String(tone?.stop?.fret));
      for (const [edge, distance] of Object.entries(margins)) expect(distance, `${where}, ${edge}`).toBeGreaterThan(0);
      expect(Math.abs(left - right) / 2, where).toBeLessThan(0.6);
      expect(Math.abs(top - bottom) / 2, where).toBeLessThan(1.6 * scale);
    }
    if (tone?.articulation) {
      const ink = nearest.box;
      const hit = noteAt(layout.geometry, ink.x + ink.width / 2, ink.y + ink.height / 2);
      expect(hit, where).toMatchObject({ note, event, view });
    }
  }
  // Every head and every label belongs to a note.
  expect([...unused]).toEqual([]);
  // No TAB label covers another one.
  const labels = painted.filter(({ text }) => /^(?:\d+|x)$/.test(text));
  for (const [index, { text, box }] of labels.entries()) {
    const covered = labels.slice(index + 1).filter((other) => meets(box, other.box));
    expect(covered, `under ${text}`).toEqual([]);
  }
}

describe.each(Object.entries(SCORES))("%s", (name, sketch) => {
  test.each([0.75, 1, 2])("has each box around the ink of its note at scale %s", async (scale) => {
    const { layout, painted } = await paint({ ...sketch, session: `${name} at ${scale}` }, scale);
    expectInkInBoxes(sketch, layout, painted, scale);
  });
});

const marked = (articulation: FrettedArticulation, name: string, written: string, string: number, fret: number) => ({
  ...fretted(name, written, string, fret),
  articulation,
});

test.each([0.75, 1, 2])("paints dead-note heads and labels and four staff articulations at scale %s", async (scale) => {
  const score = guitar(
    [
      notes("single", "0", quarter, marked("dead", "solo", "A5", 1, 5)),
      notes("chord", "1", quarter, marked("dead", "chord x", "G5", 1, 3), fretted("sibling", "B4", 2, 0)),
      notes("mixed", "2", quarter, marked("dead", "mixed x", "E5", 1, 0), fretted("mixed 12", "E6", 1, 12)),
      notes("pair", "3", quarter, marked("dead", "first x", "E5", 1, 0), marked("dead", "second x", "E6", 1, 12)),
    ],
    [
      notes("staccato", "0", quarter, marked("staccato", "dot", "A4", 3, 2)),
      notes("accent", "1", quarter, marked("accent", "wedge", "D5", 2, 3)),
      notes("heavy accent", "2", quarter, marked("heavyAccent", "marcato", "B5", 1, 7)),
      notes("tenuto", "3", quarter, marked("tenuto", "dash", "C5", 2, 1)),
    ],
  );
  const { layout, painted } = await paint({ ...score, session: `articulations at ${scale}` }, scale);
  expectInkInBoxes(score, layout, painted, scale);
  expect(painted.filter(({ text }) => text === "\uE0AA")).toHaveLength(5);
  expect(painted.filter(({ text }) => text === "x")).toHaveLength(5);
  const signs = await page.locator("#host svg g.at text").allTextContents();
  for (const kind of [/^[\uE4A2\uE4A3]$/, /^[\uE4A0\uE4A1]$/, /^[\uE4AC\uE4AD]$/, /^[\uE4A4\uE4A5]$/]) {
    expect(signs.filter((sign) => kind.test(sign))).toHaveLength(1);
  }
});

test("a bar wider than the page is painted in full", async () => {
  const score = guitar(blank(), alternating({ fret: 12, written: "E6" }));
  const { layout, painted } = await paint({ ...score, session: "wide" }, 2, 640);
  expect(layout.width).toBeGreaterThan(1000);
  expect(painted).toHaveLength(32);
  expectInkInBoxes(score, layout, painted, 2);
  // The ink of a number leaves room for the empty place after it.
  const numbers = painted.filter(({ text }) => text === "12").sort((a, b) => a.box.x - b.box.x);
  const gaps = layout.geometry.cells.filter(({ measure, event }) => measure === "m2" && event === null);
  for (const [index, { x }] of gaps.entries()) {
    const [before, after] = [numbers[index]?.box, numbers[index + 1]?.box];
    expect((before?.x ?? 0) + (before?.width ?? 0)).toBeLessThan(x);
    if (after) expect(after.x).toBeGreaterThan(x);
  }
});
