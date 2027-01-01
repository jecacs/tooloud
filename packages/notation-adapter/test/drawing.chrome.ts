import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { type Browser, chromium, type Page } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import { afterAll, beforeAll, describe, expect, test } from "vitest";
import type { Box, FrettedArticulation, Layout, NoteView, ScoreWindow, VoiceFocus } from "../src/contract.ts";
import { noteAt } from "../src/index.ts";
import type {} from "./chrome/page.ts";
import { alternating, blank, drum, GUITAR, guitar, note, notes, rest, scoreWindow, space, value } from "./scores.ts";
import { denseRhythm, gappedRhythms, mixedRhythm } from "./short-rhythm.ts";

let server: ViteDevServer;
let browser: Browser;
let page: Page;
const evidence = process.env.TOO_LOUD_DRAWING_EVIDENCE;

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

async function show(score: ScoreWindow, width: number, scale: number, focus?: VoiceFocus): Promise<Layout> {
  return page.evaluate(([score, width, scale, focus]) => window.lab.show(score, width, scale, focus), [
    score,
    width,
    scale,
    focus,
  ] as const);
}

async function screenshot(name: string) {
  if (evidence) await page.screenshot({ path: join(evidence, name) });
}

/** Photographs each head and fret number, and optionally each visible accidental, in the viewport. */
async function photographInk(scale: number, threshold = 127, accidentals = false) {
  const reach = 22 * scale;
  const groups = await page.evaluate(([reach, accidentals]) => window.lab.group(reach, accidentals), [
    reach,
    accidentals,
  ] as const);
  const painted: { text: string; box: Box; darkest: number }[] = [];
  for (let index = 0; index < groups; index++) {
    await page.evaluate((index) => window.lab.reveal(index), index);
    const png = (await page.screenshot()).toString("base64");
    painted.push(
      ...(await page.evaluate(([index, reach, png, threshold]) => window.lab.ink(index, reach, png, threshold), [
        index,
        reach,
        png,
        threshold,
      ] as const)),
    );
  }
  return painted;
}

/** Shows the whole layout before photographing every head and fret number. */
async function paint(score: ScoreWindow, scale: number, width = 980 * scale, screenshotName?: string) {
  const layout = await show(score, width, scale);
  await page.setViewportSize({ width: Math.ceil(layout.width), height: Math.ceil(layout.height) });
  if (screenshotName) await screenshot(screenshotName);
  return { layout, painted: await photographInk(scale) };
}

/** Compares every box with the ink of its note, and leaves no ink without a box. */
function expectInkInBoxes(
  score: ScoreWindow,
  layout: Layout,
  painted: { text: string; box: Box }[],
  scale: number,
  checkHits = false,
) {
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
    if (checkHits || tone?.articulation) {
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

test("redraws a mixed short rhythm with the same heads and fret numbers at both scales", async () => {
  expect(
    await page.evaluate(() =>
      [...document.fonts].some(({ family, status }) => family === "Bravura" && status === "loaded"),
    ),
  ).toBe(true);
  const headWidths: number[] = [];
  for (const [width, scale] of [
    [980, 1],
    [390, 1.25],
  ] as const) {
    const { layout, painted } = await paint(mixedRhythm, scale, width, `short-rhythm-${width}.png`);
    const head = layout.geometry.notes.find(({ note, view }) => note === "written-landmark-note" && view === "staff");
    if (!head) throw new Error("Missing the written landmark's notehead.");
    headWidths.push(head.box.width);
    const signs = await page.locator("#host svg g.at text").allTextContents();
    expect(signs.filter((sign) => sign === "\uE1E7")).toHaveLength(7);
    expect(signs.filter((sign) => sign === "\uE4E6")).toHaveLength(1);
    expect(signs.filter((sign) => sign === "\uE883")).toHaveLength(2);
    expectInkInBoxes(mixedRhythm, layout, painted, scale, true);
    const targets = layout.geometry.cells.filter(({ event }) => event?.endsWith("-landmark"));
    expect(targets.map(({ staff, onset }) => [staff, onset])).toEqual([
      ["written", "1"],
      ["reference", "1"],
    ]);
    const [left, right] = targets;
    if (!left || !right) throw new Error("Missing the paired quarter-note landmark.");
    expect(Math.abs(left.x - right.x)).toBeLessThan(0.1);
  }
  const [normal, enlarged] = headWidths;
  if (normal === undefined) throw new Error("Missing the unscaled head.");
  expect(enlarged).toBeCloseTo(normal * 1.25);
});

test("scrolls compact dense triplets to the actual last heads and fret numbers", async () => {
  const width = 390;
  const height = 640;
  const scale = 1.25;
  await page.setViewportSize({ width, height });
  const host = page.locator("#host");
  await host.evaluate((element, height) => {
    element.style.height = `${height}px`;
    element.style.overflow = "auto";
  }, height);
  try {
    const layout = await show(denseRhythm, width, scale);
    expect(layout.width).toBeGreaterThan(width);
    expect(await host.evaluate((element) => element.scrollLeft)).toBe(0);
    await screenshot("dense-triplets-start.png");
    const scroll = await host.evaluate((element) => {
      element.scrollLeft = element.scrollWidth;
      return { x: element.scrollLeft, end: element.scrollWidth - element.clientWidth, width: element.clientWidth };
    });
    expect(scroll.width).toBe(width);
    expect(scroll.x).toBeGreaterThan(0);
    expect(scroll.x).toBe(scroll.end);
    await screenshot("dense-triplets-end.png");
    const ink = (await photographInk(scale))
      .filter(({ box }) => box.width > 0 && box.height > 0)
      .map(({ text, box }) => ({ text, box: { ...box, x: box.x + scroll.x } }));
    for (const [staff, fret] of [
      ["written", "3"],
      ["reference", "1"],
    ] as const) {
      const event = `${staff}-landmark`;
      const cell = layout.geometry.cells.filter((cell) => cell.staff === staff).at(-1);
      expect(cell).toMatchObject({ event, onset: "7/2" });
      const positions = layout.geometry.notes.filter((position) => position.event === event);
      expect(positions.map(({ note, view }) => [note, view])).toEqual([
        [`${event}-note`, "staff"],
        [`${event}-note`, "tab"],
      ]);
      for (const { note, view, box } of positions) {
        expect(box.x).toBeGreaterThan(scroll.x);
        expect(box.x + box.width).toBeLessThan(scroll.x + width);
        const [painted, ...others] = ink.filter((mark) => meets(box, mark.box));
        if (!painted) throw new Error(`No visible ${view} ink for ${event}.`);
        expect(others).toHaveLength(0);
        expect(painted.text).toBe(view === "staff" ? "\uE0A4" : fret);
        const point = painted.box;
        const hit = noteAt(layout.geometry, point.x + point.width / 2, point.y + point.height / 2);
        expect(hit).toMatchObject({ note, event, view });
      }
    }
    const [left, right] = layout.geometry.cells.filter(({ onset }) => onset === "7/2");
    if (!left || !right) throw new Error("Missing the paired endpoint landmark.");
    expect(Math.abs(left.x - right.x)).toBeLessThan(0.1);
  } finally {
    await host.evaluate((element) => element.removeAttribute("style"));
  }
});

test.each([
  [980, 1],
  [390, 1.25],
])("paints aligned landmark heads and fret numbers after a short gap at %i px, scale %s", async (width, scale) => {
  const example = gappedRhythms.find(({ ticks }) => ticks === 7.5);
  if (!example) throw new Error("Missing the short gap fixture.");
  const { score } = example;
  const { layout, painted } = await paint(score, scale, width, `shortened-quarter-${width}.png`);
  const signs = await page.locator("#host svg g.at text").allTextContents();
  expect(signs.filter((sign) => sign === "\uE1E7")).toHaveLength(2);
  expect(signs.filter((sign) => sign === "\uE0A4")).toHaveLength(2);
  expectInkInBoxes(score, layout, painted, scale, true);
  const targets = layout.geometry.cells.filter(({ onset }) => onset === "1");
  expect(targets.map(({ staff, event }) => [staff, event])).toEqual([
    ["written", "written-landmark"],
    ["reference", "reference-landmark"],
  ]);
  const [written, reference] = targets;
  if (!written || !reference) throw new Error("Missing the paired quarter-note landmark.");
  expect(Math.abs(written.x - reference.x)).toBeLessThan(0.1);
});

test.each([0.75, 1.25, 2])("painted heads and shared string labels follow sparse voice focus at %s", async (scale) => {
  const exercise = scoreWindow(GUITAR, [
    {
      name: "guitar",
      clef: "trebleOctaveDown",
      key: 0,
      bars: [
        [
          [notes("dead attack", "0", quarter, { ...fretted("dead", "E5", 1, 0), articulation: "dead" })],
          [notes("high attack", "0", quarter, fretted("high", "E6", 1, 12))],
        ],
      ],
    },
  ]);
  const score = {
    ...exercise,
    parts: exercise.parts.map((part) => ({
      ...part,
      staves: part.staves.map((staff) => ({
        ...staff,
        bars: staff.bars.map((bar) => ({
          ...bar,
          voices: bar.voices.map((slot) => (slot.voice === 2 ? { ...slot, voice: 4 } : slot)),
        })),
      })),
    })),
  };
  const width = 660 * scale;
  const neutral = await show(score, width, scale);
  await page.setViewportSize({ width: Math.ceil(neutral.width), height: Math.ceil(neutral.height) });
  for (const voice of [1, 4]) {
    const layout = await show(score, width, scale, { staff: "guitar", voice });
    expect(layout.geometry).toEqual(neutral.geometry);
    expect(layout.pieces.map(({ box }) => box)).toEqual(neutral.pieces.map(({ box }) => box));
    const glyphs = await photographInk(scale, 220);
    expect(glyphs).toHaveLength(4);
    for (const tone of layout.geometry.notes) {
      const { x, y, width, height } = tone.box;
      const actual = glyphs.find(({ box }) => {
        const horizontal = box.x + box.width / 2;
        const vertical = box.y + box.height / 2;
        return horizontal >= x && horizontal <= x + width && vertical >= y && vertical <= y + height;
      });
      if (!actual) throw new Error(`Missing rasterized ${tone.view} ink for ${tone.note}.`);
      if ((voice === 1) === (tone.note === "dead")) {
        expect(actual.darkest).toBeLessThan(72);
      } else {
        expect(actual.darkest).toBeGreaterThan(127);
        expect(actual.darkest).toBeLessThan(181);
      }
      expect(
        noteAt(layout.geometry, actual.box.x + actual.box.width / 2, actual.box.y + actual.box.height / 2),
      ).toMatchObject({ note: tone.note, event: tone.event, view: tone.view });
    }
  }
});

const NATURAL = "\uE261";
const SHARP = "\uE262";
const isAccidental = ({ text }: { text: string }) => /^[\uE260-\uE264]$/.test(text);

function sameLineScore(reverse: boolean, unison = false): ScoreWindow {
  const natural = [notes("natural-event", "0", quarter, fretted("natural", "F5", 1, 1)), space("1", quarter)];
  const other = [
    notes("other-event", "0", quarter, fretted("other", unison ? "F5" : "F#5", 2, unison ? 6 : 7)),
    space("1", quarter),
  ];
  return scoreWindow(GUITAR, [
    { name: "guitar", clef: "trebleOctaveDown", key: 1, bars: [reverse ? [other, natural] : [natural, other]] },
  ]);
}

type PaintedInk = Awaited<ReturnType<typeof photographInk>>;

function sameLineHeads(painted: PaintedInk) {
  const heads = painted.filter(({ text }) => text === "\uE0A4").sort((a, b) => a.box.x - b.box.x);
  expect(heads).toHaveLength(2);
  const [left, right] = heads;
  if (!left || !right) throw new Error("Missing same-line notehead ink.");
  expect(left.box.y).toBeCloseTo(right.box.y);
  return [left, right] as const;
}

function expectSeparatedHeads(painted: PaintedInk) {
  const [left, right] = sameLineHeads(painted);
  expect(right.box.x - left.box.x - left.box.width, "space between the two painted heads").toBeGreaterThan(0);
  return [left, right] as const;
}

test.each([false, true])("paints two distinct same-line spellings (reversed %s)", async (reverse) => {
  const score = sameLineScore(reverse);
  for (const [width, scale] of [
    [800, 1],
    [245, 0.75],
  ] as const) {
    const layout = await show(score, width, scale);
    await page.setViewportSize({ width: Math.ceil(layout.width), height: Math.ceil(layout.height) });
    const painted = await photographInk(scale, 127, true);
    const [left, right] = expectSeparatedHeads(painted);
    expectInkInBoxes(
      score,
      layout,
      painted.filter((ink) => !isAccidental(ink)),
      scale,
      true,
    );
    const headIds = [left, right].map(
      ({ box }) => noteAt(layout.geometry, box.x + box.width / 2, box.y + box.height / 2)?.note,
    );
    expect([...headIds].sort()).toEqual(["natural", "other"]);
    const [key, first, second] = painted.filter(isAccidental).sort((a, b) => a.box.x - b.box.x);
    expect(painted.filter(isAccidental)).toHaveLength(3);
    expect(key?.text).toBe(SHARP);
    if (!first || !second) throw new Error("Missing same-line accidental ink.");
    expect([first.text, second.text]).toEqual(headIds.map((id) => (id === "natural" ? NATURAL : SHARP)));
    expect(first.box.x + first.box.width).toBeLessThan(second.box.x);
    expect(second.box.x + second.box.width).toBeLessThan(left.box.x);
  }
});

function chromaticChord(shape: "chord" | "flat chord" | "third voice", reverse: boolean): ScoreWindow {
  const voice = (id: string, ...tones: NoteView[]) => [
    notes(`${id}-event`, "0", quarter, ...tones),
    ...blank().slice(1),
  ];
  const f = voice("natural", fretted("natural", "F5", 1, 1));
  const sharp = fretted("other", "F#5", 2, 7);
  const extra = shape === "chord" ? fretted("extra", "E5", 3, 9) : fretted("extra", "Eb5", 3, 8);
  const chord = voice("other", sharp, extra);
  const middle = voice("other", sharp);
  const third = voice("extra", fretted("extra", "G#5", 3, 13));
  const parts =
    shape === "third voice" ? (reverse ? [f, middle, third] : [third, middle, f]) : reverse ? [chord, f] : [f, chord];
  return scoreWindow(GUITAR, [{ name: "guitar", clef: "trebleOctaveDown", key: 1, bars: [parts] }]);
}

/** Reads the native active stem and any junction the adapter adds for a displaced head. */
async function activeStemInk(): Promise<Box[]> {
  return page.locator("#host svg rect").evaluateAll((rects) =>
    rects.flatMap((rect) => {
      if (getComputedStyle(rect).fill !== "rgb(0, 0, 0)") return [];
      const { x, y, width, height } = rect.getBoundingClientRect();
      return [{ x, y, width, height }];
    }),
  );
}

function expectStemConnection(head: Box, ink: readonly Box[], scale: number, note: string) {
  const reach = 0.6 * scale;
  const touches = (a: Box, b: Box) =>
    meets({ x: a.x - reach, y: a.y - reach, width: a.width + 2 * reach, height: a.height + 2 * reach }, b);
  const stems = ink.filter(({ width, height }) => width > 0 && width < 2 * scale && height > 10 * scale);
  expect(
    stems.some(
      (stem) =>
        touches(stem, head) ||
        ink.some((join) => Math.abs(join.height - stem.width) < 0.1 && touches(stem, join) && touches(join, head)),
    ),
    `active stem joins ${note}`,
  ).toBe(true);
}

const chromaticSizes = [
  [800, 1],
  [245, 0.75],
] as const;

describe.each(["chord", "flat chord", "third voice"] as const)("same-line %s", (shape) => {
  test.each(
    chromaticSizes.flatMap(
      ([width, scale]) =>
        [
          [width, scale, false],
          [width, scale, true],
        ] as const,
    ),
  )("clears every sign and the altered heads at %i px, scale %s, reversed %s", async (width, scale, reverse) => {
    const score = chromaticChord(shape, reverse);
    const neutral = await show(score, width, scale);
    await page.setViewportSize({ width: Math.ceil(neutral.width), height: Math.ceil(neutral.height) });
    const voices = score.parts[0]?.staves[0]?.bars[0]?.voices ?? [];
    for (const voice of [undefined, ...voices.map(({ voice }) => voice)]) {
      const layout = voice === undefined ? neutral : await show(score, width, scale, { staff: "guitar", voice });
      const stems = voice === undefined ? [] : await activeStemInk();
      const painted = await photographInk(scale, voice === undefined ? 127 : 220, true);
      expect(layout.geometry).toEqual(neutral.geometry);
      const line = layout.geometry.lines.find(({ view }) => view === "staff");
      if (!line) throw new Error("Missing the staff.");
      // F5 is on the top line, E5 below it and G sharp 5 above it.
      const atF = ({ box }: { box: Box }) => Math.abs(box.y + box.height / 2 - line.top) < line.gap / 4;
      const heads = painted.filter(({ text }) => text === "\uE0A4");
      const signs = painted.filter(isAccidental).sort((a, b) => a.box.x - b.box.x);
      const [key, ...local] = signs;
      expect(key?.text).toBe(SHARP);
      expect(local).toHaveLength(shape === "chord" ? 2 : 3);
      const [left, right] = expectSeparatedHeads(heads.filter(atF));
      const hits = [left, right].map(
        ({ box }) => noteAt(layout.geometry, box.x + box.width / 2, box.y + box.height / 2)?.note,
      );
      expect([...hits].sort()).toEqual(["natural", "other"]);
      const fSigns = local.filter((sign) => sign.text !== "\uE260" && atF(sign));
      const neighbors = local.filter((sign) => !fSigns.includes(sign));
      expect(neighbors.map(({ text }) => text)).toEqual(
        shape === "flat chord" ? ["\uE260"] : shape === "third voice" ? [SHARP] : [],
      );
      expect(
        fSigns.map(({ text }) => text),
        "F signs follow their own heads",
      ).toEqual(hits.map((id) => (id === "natural" ? NATURAL : SHARP)));
      for (const [index, sign] of signs.entries()) {
        expect(
          signs.slice(index + 1).filter((other) => meets(other.box, sign.box)),
          "accidental ink must not overlap",
        ).toEqual([]);
        expect(
          heads.filter((head) => meets(head.box, sign.box)),
          "accidental must clear every head",
        ).toEqual([]);
      }
      expectInkInBoxes(
        score,
        layout,
        painted.filter((ink) => !isAccidental(ink)),
        scale,
        true,
      );
      const identities = voices.flatMap(({ cells }) =>
        cells.flatMap((cell) =>
          cell.kind === "notes" ? cell.notes.map(({ note }) => [note, cell.event] as const) : [],
        ),
      );
      for (const [note, event] of identities) {
        expect(
          layout.geometry.notes
            .filter((hit) => hit.note === note)
            .map((hit) => [hit.event, hit.view])
            .sort(),
        ).toEqual([
          [event, "staff"],
          [event, "tab"],
        ]);
      }
      if (voice === undefined) continue;
      const activeNames = new Set(
        voices
          .find((lane) => lane.voice === voice)
          ?.cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes.map(({ note }) => note) : [])),
      );
      const owners = [...hits, "extra"];
      const ownedSigns = [...fSigns, ...neighbors];
      for (const [index, glyph] of ownedSigns.entries()) {
        expect(glyph.darkest < 127, `active sign for ${owners[index]}`).toBe(activeNames.has(owners[index] ?? ""));
      }
      for (const glyph of heads) {
        const { box } = glyph;
        const hit = noteAt(layout.geometry, box.x + box.width / 2, box.y + box.height / 2);
        const active = activeNames.has(hit?.note ?? "");
        expect(glyph.darkest < 127, `active head for ${hit?.note}`).toBe(active);
        if (active && hit) expectStemConnection(box, stems, scale, hit.note);
      }
    }
  });
});

describe.each([
  ["F-flat", "Fb5", "\uE260", 9],
  ["F-double-sharp", "F##5", "\uE263", 12],
] as const)("same-height %s chord prefix", (_name, written, accidental, fret) => {
  const tones = [
    { id: "natural", event: "natural-event", sign: NATURAL, fret: 1 },
    { id: "sharp", event: "chord-event", sign: SHARP, fret: 7 },
    { id: "companion", event: "chord-event", sign: accidental, fret },
  ];
  const natural = [notes("natural-event", "0", quarter, fretted("natural", "F5", 1, 1)), ...blank().slice(1)];
  const chord = [
    notes("chord-event", "0", quarter, fretted("sharp", "F#5", 2, 7), fretted("companion", written, 3, fret)),
    ...blank().slice(1),
  ];
  test.each(
    chromaticSizes.flatMap(
      ([width, scale]) =>
        [
          [width, scale, false],
          [width, scale, true],
        ] as const,
    ),
  )("paints the signs in head order at %i px, scale %s, reversed %s", async (width, scale, reverse) => {
    const score = scoreWindow(GUITAR, [
      {
        name: "guitar",
        clef: "trebleOctaveDown",
        key: 1,
        bars: [reverse ? [natural, chord] : [chord, natural]],
      },
    ]);
    const neutral = await show(score, width, scale);
    await page.setViewportSize({ width: Math.ceil(neutral.width), height: Math.ceil(neutral.height) });
    for (const voice of [undefined, 1, 2]) {
      const layout = voice === undefined ? neutral : await show(score, width, scale, { staff: "guitar", voice });
      const stems = voice === undefined ? [] : await activeStemInk();
      const painted = await photographInk(scale, voice === undefined ? 127 : 220, true);
      expect(layout.geometry).toEqual(neutral.geometry);
      const heads = painted.filter(({ text }) => text === "\uE0A4").sort((a, b) => a.box.x - b.box.x);
      expect(heads).toHaveLength(3);
      const [key, ...local] = painted.filter(isAccidental).sort((a, b) => a.box.x - b.box.x);
      expect(key?.text).toBe(SHARP);
      expect(local).toHaveLength(3);
      const owned = heads.map(({ box }) => {
        const hit = noteAt(layout.geometry, box.x + box.width / 2, box.y + box.height / 2);
        const tone = tones.find(({ id }) => id === hit?.note);
        if (!tone) throw new Error("Missing the painted head's note.");
        expect(hit).toMatchObject({ note: tone.id, event: tone.event, view: "staff" });
        return tone;
      });
      expect(owned.map(({ id }) => id).sort()).toEqual(["companion", "natural", "sharp"]);
      expect(
        local.map(({ text }) => text),
        "same-height signs follow their own painted heads",
      ).toEqual(owned.map(({ sign }) => sign));
      for (const group of [[key, ...local], heads]) {
        for (const [index, glyph] of group.entries()) {
          if (!glyph) throw new Error("Missing a measured glyph.");
          expect(glyph.box.width).toBeGreaterThan(0);
          expect(glyph.box.height).toBeGreaterThan(0);
          const next = group[index + 1];
          if (next) expect(glyph.box.x + glyph.box.width).toBeLessThan(next.box.x);
        }
      }
      const lastSign = local.at(-1)?.box;
      if (!lastSign) throw new Error("Missing the sign nearest the heads.");
      expect(lastSign.x + lastSign.width, "all signs clear the leftmost head").toBeLessThan(heads[0]?.box.x ?? 0);
      for (const head of heads) {
        expect(local.filter((sign) => meets(sign.box, head.box))).toEqual([]);
      }
      expectInkInBoxes(
        score,
        layout,
        painted.filter((ink) => !isAccidental(ink)),
        scale,
        true,
      );
      for (const [index, tone] of owned.entries()) {
        const tab = painted.find(({ text }) => text === String(tone.fret));
        if (!tab) throw new Error(`Missing the painted fret for ${tone.id}.`);
        expect(noteAt(layout.geometry, tab.box.x + tab.box.width / 2, tab.box.y + tab.box.height / 2)).toMatchObject({
          note: tone.id,
          event: tone.event,
          view: "tab",
        });
        if (voice === undefined) continue;
        const head = heads[index];
        if (!head) throw new Error(`Missing the painted head for ${tone.id}.`);
        const active = voice === ((tone.id === "natural") === reverse ? 1 : 2);
        expect(head.darkest < 127).toBe(active);
        expect((local[index]?.darkest ?? 255) < 127).toBe(active);
        if (active) expectStemConnection(head.box, stems, scale, tone.id);
      }
    }
  });
});

const interleavedPitches = {
  natural: { written: "F5", string: 1, fret: 1, sign: NATURAL },
  sharp: { written: "F#5", string: 2, fret: 7, sign: SHARP },
  flat: { written: "Fb5", string: 3, fret: 9, sign: "\uE260" },
  double: { written: "F##5", string: 3, fret: 12, sign: "\uE263" },
  flat4: { written: "Fb5", string: 4, fret: 14, sign: "\uE260" },
  doubleFlat: { written: "Fbb5", string: 4, fret: 13, sign: "\uE264" },
  landmark: { written: "D5", string: 5, fret: 17, sign: "" },
  neighbor: { written: "D#5", string: 5, fret: 18, sign: SHARP },
} as const;

type InterleavedPitch = keyof typeof interleavedPitches;

const interleavedCases = [
  { name: "three voices", attacks: [["landmark"], ["sharp", "flat"], ["natural"]] },
  { name: "three voices with voices 2 and 3 swapped", attacks: [["landmark"], ["natural"], ["sharp", "flat"]] },
  { name: "four voices", attacks: [["landmark"], ["sharp", "flat"], ["natural"], ["doubleFlat"]] },
  {
    name: "four voices with voices 2 and 3 swapped",
    attacks: [["landmark"], ["natural"], ["sharp", "flat"], ["doubleFlat"]],
  },
  { name: "four separate altered voices", attacks: [["natural"], ["sharp"], ["double"], ["flat4"]] },
  { name: "nearby sign on beat two", attacks: [["neighbor"], ["sharp", "flat"], ["natural"], ["doubleFlat"]] },
] as const satisfies readonly { readonly name: string; readonly attacks: readonly (readonly InterleavedPitch[])[] }[];

describe.each(interleavedCases)("interleaved signs in $name", ({ attacks }) => {
  test.each(chromaticSizes)("follows the onset-wide head order at %i px, scale %s", async (width, scale) => {
    const shifted = attacks.some((chord) => chord.some((id) => id === "neighbor"));
    const owners = attacks.flatMap((chord, voice) =>
      chord.map((id) => ({
        ...interleavedPitches[id],
        id,
        voice: voice + 1,
        event: `voice-${voice + 1}-event`,
      })),
    );
    const bars = [
      attacks.map((chord, voice) => {
        const cells = blank();
        const onset = shifted ? "1" : "0";
        const tones = chord.map((id) => {
          const { written, string, fret } = interleavedPitches[id];
          return fretted(id, written, string, fret);
        });
        cells.splice(Number(onset), 1, notes(`voice-${voice + 1}-event`, onset, quarter, ...tones));
        return cells;
      }),
    ];
    const score = scoreWindow(GUITAR, [{ name: "guitar", clef: "trebleOctaveDown", key: 1, bars }]);
    const neutral = await show(score, width, scale);
    await page.setViewportSize({ width: Math.ceil(neutral.width), height: Math.ceil(neutral.height) });
    for (const voice of [undefined, ...attacks.map((_, index) => index + 1)]) {
      const layout = voice === undefined ? neutral : await show(score, width, scale, { staff: "guitar", voice });
      const stems = voice === undefined ? [] : await activeStemInk();
      const painted = await photographInk(scale, voice === undefined ? 127 : 220, true);
      expect(layout.geometry).toEqual(neutral.geometry);
      const heads = painted.filter(({ text }) => text === "\uE0A4").sort((a, b) => a.box.x - b.box.x);
      expect(heads).toHaveLength(owners.length);
      const pairedHeads = heads.map((head) => {
        const { box } = head;
        const hit = noteAt(layout.geometry, box.x + box.width / 2, box.y + box.height / 2);
        const owner = owners.find(({ id }) => id === hit?.note);
        if (!owner) throw new Error("Missing the painted head's note and voice.");
        expect(hit).toMatchObject({ note: owner.id, event: owner.event, view: "staff" });
        return { head, owner };
      });
      const row = pairedHeads.filter(({ owner }) => owner.written.startsWith("F"));
      const [key, ...local] = painted.filter(isAccidental).sort((a, b) => a.box.x - b.box.x);
      expect(key?.text).toBe(SHARP);
      const nearbySharp = pairedHeads.find(({ owner }) => owner.id === "neighbor");
      const nearby =
        nearbySharp &&
        local.find(
          ({ text, box }) =>
            text === SHARP &&
            Math.abs(box.y + box.height / 2 - nearbySharp.head.box.y - nearbySharp.head.box.height / 2) < 2 * scale,
        );
      if (nearbySharp) expect(nearby?.text).toBe(SHARP);
      const fSigns = local.filter((sign) => sign !== nearby);
      expect(
        fSigns.map(({ text }) => text),
        "onset-wide signs follow their own painted heads",
      ).toEqual(row.map(({ owner }) => owner.sign));
      for (const [index, { head }] of row.entries()) {
        const next = row[index + 1]?.head;
        if (next) expect(head.box.x + head.box.width).toBeLessThan(next.box.x);
      }
      for (const [index, sign] of local.entries()) {
        expect(sign.box.width).toBeGreaterThan(0);
        expect(sign.box.height).toBeGreaterThan(0);
        expect(local.slice(index + 1).filter((other) => meets(other.box, sign.box))).toEqual([]);
        expect(heads.filter((head) => meets(head.box, sign.box))).toEqual([]);
      }
      expectInkInBoxes(
        score,
        layout,
        painted.filter((ink) => !isAccidental(ink)),
        scale,
        true,
      );
      for (const { head, owner } of pairedHeads) {
        const tab = painted.find(({ text }) => text === String(owner.fret));
        if (!tab) throw new Error(`Missing the painted fret for ${owner.id}.`);
        expect(noteAt(layout.geometry, tab.box.x + tab.box.width / 2, tab.box.y + tab.box.height / 2)).toMatchObject({
          note: owner.id,
          event: owner.event,
          view: "tab",
        });
        if (voice === undefined) continue;
        const active = voice === owner.voice;
        expect(head.darkest < 127).toBe(active);
        if (active) expectStemConnection(head.box, stems, scale, owner.id);
      }
      if (voice === undefined) continue;
      for (const [index, { owner }] of row.entries())
        expect((fSigns[index]?.darkest ?? 255) < 127).toBe(voice === owner.voice);
      if (nearby && nearbySharp) expect(nearby.darkest < 127).toBe(voice === nearbySharp.owner.voice);
    }
  });
});

test("allows equal same-line spellings to share a head", async () => {
  const score = sameLineScore(false, true);
  const { painted } = await paint(score, 1);
  const [left, right] = sameLineHeads(painted);
  expect(left.box).toEqual(right.box);
});

test("same-line ink check rejects actually coincident heads", async () => {
  const scale = 1;
  const score = sameLineScore(false);
  const layout = await show(score, 800, scale);
  await page.setViewportSize({ width: Math.ceil(layout.width), height: Math.ceil(layout.height) });
  expectSeparatedHeads(await photographInk(scale));
  await show(score, 800, scale);
  await page.evaluate(() => {
    const [first, second] = [...document.querySelectorAll("#host svg g.at text")]
      .filter(({ textContent }) => textContent === "\uE0A4")
      .map(({ parentElement }) => parentElement);
    const transform = first?.getAttribute("transform");
    if (!second || !transform) throw new Error("Missing the two rendered heads to superimpose.");
    second.setAttribute("transform", transform);
  });
  const coincident = await photographInk(scale);
  expect(() => expectSeparatedHeads(coincident)).toThrow("space between the two painted heads");
});

test.each([false, true])("same-line heads and signs keep their voice focus (reversed %s)", async (reverse) => {
  const scale = 1;
  const score = sameLineScore(reverse);
  const neutral = await show(score, 800, scale);
  await page.setViewportSize({ width: Math.ceil(neutral.width), height: Math.ceil(neutral.height) });
  for (const voice of [1, 2]) {
    const layout = await show(score, 800, scale, { staff: "guitar", voice });
    expect(layout.geometry).toEqual(neutral.geometry);
    const painted = await photographInk(scale, 220, true);
    const heads = expectSeparatedHeads(painted);
    const signs = painted
      .filter(isAccidental)
      .sort((a, b) => a.box.x - b.box.x)
      .slice(1);
    expect(signs).toHaveLength(2);
    const active = (voice === 1) !== reverse ? "natural" : "other";
    for (const [index, head] of heads.entries()) {
      const { box } = head;
      const hit = noteAt(layout.geometry, box.x + box.width / 2, box.y + box.height / 2);
      if (!hit) throw new Error("A painted head has no linked identity.");
      const sign = signs[index];
      expect(sign?.text).toBe(hit.note === "natural" ? NATURAL : SHARP);
      const limit = 127;
      if (hit.note === active) {
        expect(head.darkest).toBeLessThan(limit);
        expect(sign?.darkest).toBeLessThan(limit);
      } else {
        expect(head.darkest).toBeGreaterThan(limit);
        expect(sign?.darkest).toBeGreaterThan(limit);
      }
    }
  }
});

test.each([
  [800, "attack", 1],
  [250, "destination", 2],
] as const)(
  "paints the cross-bar natural at its source and the %s px system's %s",
  async (width, secondTone, count) => {
    const source = { ...fretted("source", "F5", 1, 1), tieTo: "destination" };
    const destination = { ...fretted("destination", "F5", 1, 1), tieFrom: "source" };
    const score = guitar(
      [...blank().slice(0, 3), notes("source-event", "3", quarter, source)],
      [
        notes("destination-event", "0", quarter, destination),
        space("1", quarter),
        notes("attack-event", "2", quarter, fretted("attack", "F5", 1, 1)),
        space("3", quarter),
      ],
    );
    const layout = await show(score, width, 1);
    await page.setViewportSize({ width: Math.ceil(layout.width), height: Math.ceil(layout.height) });
    const painted = await photographInk(1, 127, true);
    expectInkInBoxes(
      score,
      layout,
      painted.filter((ink) => !isAccidental(ink)),
      1,
      true,
    );
    const naturals = painted
      .filter(({ text }) => text === NATURAL)
      .sort((a, b) => a.box.y - b.box.y || a.box.x - b.box.x);
    expect(naturals).toHaveLength(2);
    for (const [index, id] of ["source", secondTone].entries()) {
      const sign = naturals[index]?.box;
      const head = layout.geometry.notes.find(({ view, note }) => view === "staff" && note === id)?.box;
      if (!sign || !head) throw new Error(`Missing the natural or head for ${id}.`);
      expect(head.x - sign.x - sign.width, id).toBeGreaterThan(0);
      expect(head.x - sign.x, id).toBeLessThan(25);
      expect(Math.abs(sign.y + sign.height / 2 - head.y - head.height / 2), id).toBeLessThan(3);
    }
    for (const view of ["staff", "tab"] as const) {
      expect(await page.locator(`path[data-tie="${view}"]`).count()).toBe(count);
    }
    const staffSystems = new Set(layout.geometry.lines.filter(({ view }) => view === "staff").map(({ top }) => top));
    expect(staffSystems.size).toBe(count);
  },
);

function staggeredAccidentals(key: number, earlyVoice: number): ScoreWindow {
  const first = notes("early-event", "0", quarter, fretted("early", key ? "F5" : "F#5", 1, key ? 1 : 2));
  const third = notes("late-event", "2", quarter, fretted("late", "F5", 1, 1));
  const voices = Array.from({ length: earlyVoice ? 2 : 1 }, blank);
  voices[earlyVoice === 2 ? 1 : 0]?.splice(0, 1, first);
  voices[earlyVoice === 1 ? 1 : 0]?.splice(2, 1, third);
  return scoreWindow(GUITAR, [{ name: "guitar", clef: "trebleOctaveDown", key, bars: [voices] }]);
}

function expectStaggeredInk(
  score: ScoreWindow,
  layout: Layout,
  painted: Awaited<ReturnType<typeof photographInk>>,
  scale: number,
  key: number,
): void {
  expectInkInBoxes(
    score,
    layout,
    painted.filter((glyph) => !isAccidental(glyph)),
    scale,
    true,
  );
  expectStaggeredSigns(layout, painted.filter(isAccidental), scale, key);
  const identities = [...layout.geometry.notes]
    .sort((a, b) => a.view.localeCompare(b.view) || a.box.x - b.box.x)
    .map(({ view, note, event }) => [view, note, event]);
  expect(identities, "staggered accidental linked identities by view and position").toEqual([
    ["staff", "early", "early-event"],
    ["staff", "late", "late-event"],
    ["tab", "early", "early-event"],
    ["tab", "late", "late-event"],
  ]);
}

function expectStaggeredSigns(
  layout: Layout,
  signs: Awaited<ReturnType<typeof photographInk>>,
  scale: number,
  key: number,
): void {
  for (const { text, box } of signs) {
    expect(box.width, text).toBeGreaterThan(0);
    expect(box.height, text).toBeGreaterThan(0);
  }
  const remaining = new Set(signs);
  const byHead = ["early", "late"].map((id) => {
    const head = layout.geometry.notes.find(({ note, view }) => note === id && view === "staff")?.box;
    if (!head) throw new Error(`Missing staff position for ${id}.`);
    const attached = signs.filter(({ box }) => {
      const gap = head.x - (box.x + box.width);
      const vertical = Math.abs(box.y + box.height / 2 - (head.y + head.height / 2));
      return gap > 0 && gap < 18 * scale && vertical < 3 * scale;
    });
    for (const sign of attached) remaining.delete(sign);
    return attached.map(({ text }) => text);
  });
  const keySigns = [...remaining];
  expect(
    keySigns.map(({ text }) => text),
    "key signature ink",
  ).toEqual(key ? [SHARP] : []);
  if (key) {
    const sign = keySigns[0]?.box;
    const early = layout.geometry.notes.find(({ note, view }) => note === "early" && view === "staff")?.box;
    if (!sign || !early) throw new Error("Missing the key signature or the first head.");
    expect(sign.x + sign.width, "key sharp precedes the music").toBeLessThan(early.x);
  }
  expect(byHead, "staggered accidental ink at beats 1 and 3").toEqual(key ? [[NATURAL], []] : [[SHARP], [NATURAL]]);
}

test.each([
  { name: "G, Voice 2 first", key: 1, earlyVoice: 2 },
  { name: "G, Voice 1 first", key: 1, earlyVoice: 1 },
  { name: "G, one voice", key: 1, earlyVoice: 0 },
  { name: "C, Voice 2 first", key: 0, earlyVoice: 2 },
  { name: "C, Voice 1 first", key: 0, earlyVoice: 1 },
])("paints a staggered accidental in $name", async ({ key, earlyVoice }) => {
  const score = staggeredAccidentals(key, earlyVoice);
  expect(
    await page.evaluate(() =>
      [...document.fonts].some(({ family, status }) => family === "Bravura" && status === "loaded"),
    ),
  ).toBe(true);
  for (const [width, scale] of [
    [800, 1],
    [600, 1.25],
  ] as const) {
    const layout = await show(score, width, scale);
    await page.setViewportSize({ width: Math.ceil(layout.width), height: Math.ceil(layout.height) });
    expectStaggeredInk(score, layout, await photographInk(scale, 127, true), scale, key);
  }
});

test("the staggered accidental ink check rejects a missing or hidden natural", async () => {
  const key = 1;
  const scale = 1;
  const score = staggeredAccidentals(key, 2);
  for (const change of ["hide", "remove"] as const) {
    const layout = await show(score, 800, scale);
    await page.setViewportSize({ width: Math.ceil(layout.width), height: Math.ceil(layout.height) });
    const natural = page.locator("#host svg g.at text").filter({ hasText: NATURAL });
    await expect(natural.count()).resolves.toBe(1);
    await natural.evaluate((element, change) => {
      if (change === "hide") (element as SVGTextElement).style.visibility = "hidden";
      else element.remove();
    }, change);
    const painted = await photographInk(scale, 127, true);
    expectInkInBoxes(
      score,
      layout,
      painted.filter((glyph) => !isAccidental(glyph)),
      scale,
      true,
    );
    expect(() => expectStaggeredSigns(layout, painted.filter(isAccidental), scale, key)).toThrow(
      "staggered accidental ink at beats 1 and 3",
    );
  }
  const restored = await show(score, 800, scale);
  expectStaggeredInk(score, restored, await photographInk(scale, 127, true), scale, key);
});

test("the staggered accidental check rejects a mislabeled event on a painted fret", async () => {
  const key = 1;
  const scale = 1;
  const score = staggeredAccidentals(key, 2);
  const layout = await show(score, 800, scale);
  await page.setViewportSize({ width: Math.ceil(layout.width), height: Math.ceil(layout.height) });
  const painted = await photographInk(scale, 127, true);
  const mislabeled: Layout = {
    ...layout,
    geometry: {
      ...layout.geometry,
      notes: layout.geometry.notes.map((row) =>
        row.view === "tab" && row.note === "early" ? { ...row, event: "late-event" } : row,
      ),
    },
  };
  expect(() => expectStaggeredInk(score, mislabeled, painted, scale, key)).toThrow(
    "staggered accidental linked identities by view and position",
  );
  expectStaggeredInk(score, layout, painted, scale, key);
});

test("keeps the staggered accidental planner's shared unison sign dark under either voice focus", async () => {
  const scale = 1;
  const score = scoreWindow(GUITAR, [
    {
      name: "guitar",
      clef: "trebleOctaveDown",
      key: 1,
      bars: [
        [
          [notes("first-event", "0", quarter, fretted("first", "F5", 1, 1)), space("1", quarter)],
          [notes("second-event", "0", quarter, fretted("second", "F5", 2, 6)), space("1", quarter)],
        ],
      ],
    },
  ]);
  const neutral = await show(score, 800, scale);
  await page.setViewportSize({ width: Math.ceil(neutral.width), height: Math.ceil(neutral.height) });
  for (const voice of [1, 2]) {
    const focused = await show(score, 800, scale, { staff: "guitar", voice });
    expect(focused.geometry).toEqual(neutral.geometry);
    const signs = (await photographInk(scale, 220, true)).filter(({ text }) => text === NATURAL);
    expect(signs).toHaveLength(1);
    expect(signs[0]?.box.width).toBeGreaterThan(0);
    expect(signs[0]?.box.height).toBeGreaterThan(0);
    expect(signs[0]?.darkest).toBeLessThan(72);
  }
});
