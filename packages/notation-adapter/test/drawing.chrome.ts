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
