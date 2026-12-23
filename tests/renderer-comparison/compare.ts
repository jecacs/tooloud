/**
 * Compares the two notation renderers on the same scores in the installed
 * Google Chrome.
 *
 *   node tests/renderer-comparison/compare.ts <folder for pictures and numbers>
 *
 * Both draw through the same interface in the same page. Whether a drawing is
 * right is decided by the score and by the painted pixels, not by the renderer.
 * README.md explains the results.
 */
import { mkdirSync, writeFileSync } from "node:fs";
import { cpus, loadavg, release } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { brotliCompressSync, gzipSync } from "node:zlib";
import type { Box, CellBox, Geometry, NoteView, ScoreWindow, View } from "@too-loud/notation-adapter";
import { type Browser, chromium, type Page } from "playwright-core";
import { build, preview } from "vite";
import { cellAt, linesAt, noteAt, placeAt, stringAt } from "../../packages/notation-adapter/src/hit.ts";
import type { Comparison, Ink, RendererName, Sign } from "./page.ts";
import { readScores, type ScoreName } from "./scores.ts";

declare global {
  interface Window {
    comparison: Comparison;
  }
}

const NAMES: readonly RendererName[] = ["alphaTab", "verovio"];
const WIDTH = 1200;
/** Pictures have two pixels for each point of the page. */
const RATIO = 2;

const [folder] = process.argv.slice(2);
if (!folder) throw new Error("Name a folder for the pictures and numbers.");
const out = resolve(folder);
mkdirSync(out, { recursive: true });

// ------------------------------------------------------- what the score says

interface Tone {
  readonly name: string;
  readonly staff: string;
  readonly measure: string;
  /** Where the note belongs on the staff: 0 on the bottom line, 1 in the space above it. */
  readonly place: number;
  /** Null for an instrument without frets. */
  readonly string: number | null;
}

/** Where drummers read the bass drum, the snare and the closed hi-hat, by MIDI number. */
const DRUMS: Readonly<Record<number, number>> = { 36: 1, 38: 5, 42: 9 };

/** The accidentals that the score `spelling` needs under one sharp, note by note. */
const SPELLING = ["", "♮", "", "♯", "", "♭", "♮", "𝄪", "", "𝄫", "♯"];

function tonesOf(score: ScoreWindow): Tone[] {
  const bars = score.parts.flatMap(({ staves }) =>
    staves.flatMap(({ staff, bars }) => bars.map((bar) => ({ staff, bar }))),
  );
  return bars.flatMap(({ staff, bar: { measure, clef, voices } }) => {
    const notes = voices.flatMap(({ cells }) => cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])));
    return notes.map((note) => {
      return { name: note.note, staff, measure, place: placeOf(note, clef), string: note.stop?.string ?? null };
    });
  });
}

/** The bottom line is E4 under a treble clef and G2 under a bass clef. A small 8 at the clef moves nothing. */
function placeOf({ written, midi }: NoteView, clef: string): number {
  if (!written) return DRUMS[midi ?? 0] ?? Number.NaN;
  const bottom = clef.startsWith("treble") ? 4 * 7 + 2 : 2 * 7 + 4;
  return written.octave * 7 + "CDEFGAB".indexOf(written.step) - bottom;
}

// -------------------------------------------------- what the geometry claims

const center = ({ x, y, width, height }: Box) => ({ x: x + width / 2, y: y + height / 2 });
const largest = (numbers: readonly number[]) => (numbers.length ? round(Math.max(...numbers)) : 0);
const round = (value: number, digits = 2) => Number(value.toFixed(digits));

/** Looks up each note in each of its views. */
function boxesOf(score: ScoreWindow, geometry: Geometry) {
  const boxes = new Map(geometry.notes.map((box) => [`${box.note} ${box.view}`, box]));
  const lines = new Map(geometry.lines.map((box) => [`${box.staff} ${box.measure} ${box.view}`, box]));
  return tonesOf(score).flatMap((tone) => {
    const views: readonly View[] = tone.string === null ? ["staff"] : ["staff", "tab"];
    return views.map((view) => ({
      tone,
      view,
      found: boxes.get(`${tone.name} ${view}`),
      lines: lines.get(`${tone.staff} ${tone.measure} ${view}`),
    }));
  });
}

/**
 * Checks that each note has its boxes and that they lie where the music puts
 * them. A head may leave its column to make room for its neighbour, and so may
 * a number that shares its string.
 */
function placesOf(score: ScoreWindow, geometry: Geometry) {
  const missing: string[] = [];
  const offLine: number[] = [];
  const offColumn: Record<View, number[]> = { staff: [], tab: [] };
  const columns = new Map(geometry.cells.map(({ event, x }) => [event, x]));
  for (const { tone, view, found, lines } of boxesOf(score, geometry)) {
    if (!found || !lines) {
      missing.push(`${tone.name} in the ${view}`);
      continue;
    }
    const { x, y } = center(found.box);
    const row = view === "tab" ? (tone.string ?? 0) - 1 : lines.count - 1 - tone.place / 2;
    offLine.push(Math.abs(y - lines.top - row * lines.gap) / lines.gap);
    offColumn[view].push(Math.abs(x - (columns.get(found.event) ?? Number.NaN)));
  }
  return {
    boxes: geometry.notes.length,
    missing,
    gapsOffLine: largest(offLine),
    headOffColumn: largest(offColumn.staff),
    fretOffColumn: largest(offColumn.tab),
  };
}

/** Clicks on every note and beside it, and on every column, and lists the wrong answers. */
function hitsOf(score: ScoreWindow, geometry: Geometry) {
  const hits = { notes: tally(), positions: tally(), columns: tally() };
  for (const { tone, view, found } of boxesOf(score, geometry)) {
    if (!found) continue;
    const { x, y } = center(found.box);
    hits.notes.expect(`${tone.name} in the ${view}`, noteAt(geometry, x, y)?.note, tone.name);
    // The string or the place for a new note at the same height.
    const lines = linesAt(geometry, x, y);
    const isHere = lines?.view === view && lines.measure === tone.measure;
    const position = isHere ? (view === "tab" ? stringAt(lines, y) : placeAt(lines, y)) : `the ${lines?.view}`;
    hits.positions.expect(`${view} at ${tone.name}`, position, view === "tab" ? tone.string : tone.place);
  }
  for (const cell of geometry.cells) {
    const { staff, voice, measure, index, x, end } = cell;
    for (const at of [x, (x + end) / 2]) {
      hits.columns.expect(`cell ${index} of ${measure}`, cellAt(geometry, staff, voice, measure, at)?.index, index);
    }
    if (cell.event === null) hits.columns.expect(`empty time at ${round(x)}`, noteIn(geometry, cell), null);
  }
  return hits;
}

const tally = () => {
  const wrong: string[] = [];
  const counted = { clicks: 0, wrong };
  const expect = (what: string, found: unknown, wanted: unknown) => {
    counted.clicks += 1;
    if (found !== wanted) wrong.push(`${what}: ${found} instead of ${wanted}`);
  };
  // The function stays out of the saved numbers.
  return Object.defineProperty(counted, "expect", { value: expect }) as typeof counted & { expect: typeof expect };
};

/** The note that answers where a column crosses the lines, if any does. */
function noteIn(geometry: Geometry, { staff, measure, x }: CellBox): string | null {
  const lines = geometry.lines.filter((box) => box.staff === staff && box.measure === measure);
  const heights = lines.flatMap(({ top, gap, count }) => Array.from({ length: count }, (_, row) => top + row * gap));
  return heights.map((y) => noteAt(geometry, x, y)?.note).find(Boolean) ?? null;
}

// ------------------------------------------------------ what the paint shows

async function shoot(page: Page, name: string): Promise<string> {
  const png = await page.locator("#host > div").screenshot({ path: join(out, `${name}.png`) });
  return png.toString("base64");
}

const inkOf = (page: Page, png: string, boxes: readonly Box[]): Promise<Ink[]> =>
  page.evaluate(([png, ratio, boxes]) => window.comparison.ink(png, ratio, boxes), [png, RATIO, boxes] as const);

/** Checks that each box holds a dark shape in its middle. */
async function paintedNotes(page: Page, png: string, geometry: Geometry) {
  const inks = await inkOf(
    page,
    png,
    geometry.notes.map(({ box }) => box),
  );
  const shares = inks.map(({ rows }) => rows.reduce((sum, row) => sum + row, 0) / rows.length);
  return {
    leastInk: round(Math.min(...shares)),
    inkOffMiddle: largest(inks.flatMap(({ offset }) => offset.map(Math.abs))),
  };
}

/**
 * Counts the rows of pixels that show more than lines in the empty time of a
 * score. A line crosses the whole time, so its rows are dark from end to end.
 */
async function paintInEmptyTime(page: Page, png: string, geometry: Geometry): Promise<number> {
  const boxes = geometry.lines.flatMap(({ staff, measure, top, gap, count }) => {
    const cells = geometry.cells.filter((cell) => cell.staff === staff && cell.measure === measure);
    return runs(cells).map((run): Box => {
      const left = (run[0]?.x ?? 0) - gap / 2;
      // The bar line stands at the end of the last cell.
      const right = (run.at(-1)?.end ?? 0) - gap;
      return { x: left, y: top - gap, width: right - left, height: (count + 1) * gap };
    });
  });
  const inks = await inkOf(page, png, boxes);
  return inks.flatMap(({ rows }) => rows).filter((row) => row > 0.02 && row < 0.98).length;
}

/** Joins the cells of empty time that follow each other. */
function runs(cells: readonly CellBox[]): CellBox[][] {
  const found: CellBox[][] = [];
  for (const cell of cells) {
    if (cell.event !== null) continue;
    const run = found.at(-1);
    if (run?.at(-1)?.index === cell.index - 1) run.push(cell);
    else found.push([cell]);
  }
  return found;
}

/** Counts the rests of the score, those in the drawing, and those that cover the column of their rest. */
function restsOf(score: ScoreWindow, geometry: Geometry, signs: readonly Sign[]) {
  const cells = score.parts.flatMap(({ staves }) =>
    staves.flatMap(({ bars }) => bars.flatMap(({ voices }) => voices.flatMap(({ cells }) => cells))),
  );
  const rests = new Set(cells.flatMap((cell) => (cell.kind === "rest" ? [cell.event] : [])));
  const drawn = signs.filter(({ code }) => /^E4[EF]/.test(code));
  const inPlace = geometry.cells.filter(({ staff, measure, event, x }) => {
    if (event === null || !rests.has(event)) return false;
    const lines = geometry.lines.find((box) => box.staff === staff && box.measure === measure && box.view === "staff");
    if (!lines) return false;
    const { top, gap } = lines;
    return drawn.some((sign) => sign.y > top && sign.y < top + 4 * gap && sign.x < x && sign.x > x - 1.2 * gap);
  });
  return { written: rests.size, drawn: drawn.length, inPlace: inPlace.length };
}

/** The signs in front of a note, by their numbers in the SMuFL standard. */
const ACCIDENTALS: Readonly<Record<string, string>> = { E260: "♭", E261: "♮", E262: "♯", E263: "𝄪", E264: "𝄫" };

function accidentalsOf(score: ScoreWindow, geometry: Geometry, signs: readonly Sign[]): string[] {
  const heads = boxesOf(score, geometry).filter(({ view }) => view === "staff");
  return heads.map(({ found }) => {
    if (!found) return "?";
    const { x, height } = found.box;
    const { y } = center(found.box);
    const before = signs.filter((sign) => sign.x < x && sign.x > x - 3 * height && Math.abs(sign.y - y) < height / 2);
    return before.map(({ code }) => ACCIDENTALS[code] ?? "").join("");
  });
}

function countOf(signs: readonly Sign[]): Record<string, number> {
  const counts: Record<string, number> = {};
  for (const { code } of signs) counts[code] = (counts[code] ?? 0) + 1;
  return Object.fromEntries(Object.entries(counts).sort());
}

// ------------------------------------------------------- one renderer at work

/** A page with one renderer that has drawn an empty score. */
class Desk {
  readonly page: Page;
  /** Milliseconds from an empty page to the first finished layout. */
  start = Number.NaN;

  static async open(browser: Browser, url: string, name: RendererName, requests: string[]): Promise<Desk> {
    const context = await browser.newContext({ viewport: { width: WIDTH, height: 900 }, deviceScaleFactor: RATIO });
    context.on("request", (request) => requests.push(request.url()));
    const desk = new Desk(await context.newPage());
    const { page } = desk;
    page.on("pageerror", (error) => console.error(name, error));
    page.on("console", (message) => message.type() === "error" && console.error(name, message.text()));
    await page.goto(url);
    const start = [name, scores.blank] as const;
    desk.start = await page.evaluate(([name, score]) => window.comparison.start(name, score), start);
    return desk;
  }

  constructor(page: Page) {
    this.page = page;
  }

  show(score: ScoreWindow, { width = WIDTH, scale = 1, paper = false } = {}) {
    const request = [score, width, scale, paper] as const;
    return this.page.evaluate(([score, ...how]) => window.comparison.show(score, ...how), request);
  }

  time(score: ScoreWindow, samples: number) {
    return this.page.evaluate(([score, samples]) => window.comparison.time(score, samples), [score, samples] as const);
  }

  close(): Promise<void> {
    return this.page.context().close();
  }
}

/** Everything about one score at its normal size. */
async function inspect(desk: Desk, name: RendererName, fixture: ScoreName, score: ScoreWindow) {
  const { page } = desk;
  const { geometry, ...size } = await desk.show(score);
  const signs = await page.evaluate(() => window.comparison.signs());
  // The whole long score is too tall for one picture.
  const png = fixture === "all256" ? null : await shoot(page, `${name}-${fixture}`);
  return {
    ...size,
    ...placesOf(score, geometry),
    ...(png && geometry.notes.length > 0 && (await paintedNotes(page, png, geometry))),
    ...(png && { strangeRowsInEmptyTime: await paintInEmptyTime(page, png, geometry) }),
    rests: restsOf(score, geometry, signs),
    signs: countOf(signs),
    ...(fixture === "spelling" && { accidentals: accidentalsOf(score, geometry, signs) }),
    ...(name === "alphaTab" && { credits: await page.evaluate(() => window.comparison.credits()) }),
    hits: hitsOf(score, geometry),
  };
}

async function inspectAll(browser: Browser, url: string, name: RendererName, requests: string[]) {
  const desk = await Desk.open(browser, url, name, requests);
  const { page } = desk;
  const drawings: Partial<Record<ScoreName, Awaited<ReturnType<typeof inspect>>>> = {};
  for (const [fixture, score] of Object.entries(scores) as [ScoreName, ScoreWindow][]) {
    drawings[fixture] = await inspect(desk, name, fixture, score);
  }

  const scaled: Record<string, object> = {};
  for (const scale of [0.75, 2]) {
    for (const fixture of ["riff", "chords", "piano", "percussion", "clarinet", "last16"] as const) {
      const { geometry } = await desk.show(scores[fixture], { scale });
      const png = await shoot(page, `${name}-${fixture}-at-${scale}`);
      const painted = await paintedNotes(page, png, geometry);
      scaled[`${fixture} at ${scale}`] = { ...painted, hits: hitsOf(scores[fixture], geometry) };
    }
  }

  await desk.show(scores.riff);
  const access = {
    tree: await page.locator("#host").ariaSnapshot(),
    focusable: await page.locator("#host :is(a[href], button, [tabindex])").count(),
  };

  const pages: Record<string, number> = {};
  for (const fixture of ["last16", "all256"] as const) {
    // 180 mm between the margins of an A4 page, at 96 pixels to the inch.
    await desk.show(scores[fixture], { width: 680, scale: 0.8, paper: true });
    const margin = { top: "15mm", right: "15mm", bottom: "15mm", left: "15mm" };
    const pdf = await page.pdf({ path: join(out, `${name}-${fixture}.pdf`), format: "A4", margin });
    pages[fixture] = pdf.toString("latin1").match(/\/Type\s*\/Page\b/g)?.length ?? 0;
  }

  // A renderer that has drawn other things draws like a new one. The pictures
  // show a short score, because alphaTab never draws its credit line twice alike.
  const fresh = await Desk.open(browser, url, name, requests);
  const windows = [await desk.show(scores.last16), await fresh.show(scores.last16)];
  await desk.show(scores.riff);
  await fresh.show(scores.riff);
  const pictures = [await shoot(page, `${name}-used`), await shoot(fresh.page, `${name}-fresh`)];
  const places = windows.map(({ geometry }) => JSON.stringify(geometry));
  const likeFresh = { geometry: places[0] === places[1], pixels: pictures[0] === pictures[1] };
  await fresh.close();
  await desk.close();
  return { drawings, scaled, access, pages, likeFresh, requests };
}

// ------------------------------------------------------------------- the time

function spread(times: readonly number[]) {
  const sorted = [...times].sort((one, other) => one - other);
  const at = (share: number) => round(sorted[Math.round(share * (sorted.length - 1))] ?? Number.NaN, 1);
  return {
    samples: sorted.length,
    least: at(0),
    quarter: at(0.25),
    median: at(0.5),
    threeQuarters: at(0.75),
    most: at(1),
  };
}

/** The renderers take turns, so that a busy moment of the machine meets both. */
async function timeAll(browser: Browser, url: string, requests: Record<RendererName, string[]>) {
  const times: Record<string, number[]> = {};
  const keep = (what: string, more: readonly number[]) => {
    times[what] = [...(times[what] ?? []), ...more];
  };
  for (let round = 0; round < 5; round++) {
    for (const name of NAMES) {
      const desk = await Desk.open(browser, url, name, requests[name]);
      keep(`${name}: start`, [desk.start]);
      // Chrome compiles what runs often, so the first layouts do not count.
      await desk.time(scores.last16, 30);
      for (const [fixture, samples] of [
        ["riff", 12],
        ["last16", 12],
        ["all256", 6],
      ] as const) {
        const { layout, paint } = await desk.time(scores[fixture], samples);
        keep(`${name}: ${fixture} layout`, layout);
        keep(`${name}: ${fixture} paint`, paint);
      }
      await desk.close();
    }
  }
  return Object.fromEntries(Object.entries(times).map(([what, all]) => [what, spread(all)]));
}

// ----------------------------------------------------------------- everything

const scores = readScores();
const root = fileURLToPath(new URL(".", import.meta.url));
const site = join(out, "site");
const built = await build({
  root,
  logLevel: "error",
  build: { outDir: site, emptyOutDir: true, target: "es2022", assetsInlineLimit: 0, chunkSizeWarningLimit: 10_000 },
});
const files = [built].flat().flatMap((built) => ("output" in built ? built.output : []));
const server = await preview({ root, logLevel: "error", build: { outDir: site }, preview: { host: "127.0.0.1" } });
const url = server.resolvedUrls?.local[0] ?? "";
// Chrome finds no other host than this one.
const alone = "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1";
const browser = await chromium.launch({ channel: "chrome", args: [alone] });
const chrome = browser.version();
// Keep every request, including the repeated loads in fresh contexts.
const requests: Record<RendererName, string[]> = { alphaTab: [], verovio: [] };
const origin = new URL(url).origin;
try {
  const results = {
    machine: { cpu: cpus()[0]?.model, system: `${process.platform} ${release()}`, chrome, load: loadavg()[0] },
    files: files.map((file) => {
      const bytes = Buffer.from(file.type === "chunk" ? file.code : file.source);
      const [gzip, brotli] = [gzipSync(bytes).length, brotliCompressSync(bytes).length];
      return { file: file.fileName, bytes: bytes.length, gzip, brotli };
    }),
    alphaTab: await inspectAll(browser, url, "alphaTab", requests.alphaTab),
    verovio: await inspectAll(browser, url, "verovio", requests.verovio),
    times: await timeAll(browser, url, requests),
  };
  writeFileSync(join(out, "results.json"), `${JSON.stringify(results, null, 2)}\n`);

  for (const name of NAMES) {
    const { drawings, scaled, access, pages, likeFresh, requests } = results[name];
    const row = ({ hits, ...rest }: { hits: ReturnType<typeof hitsOf> }) => {
      const clicks = Object.entries(hits).map(([kind, { clicks, wrong }]) => [
        kind,
        `${clicks - wrong.length}/${clicks}`,
      ]);
      return { ...rest, ...Object.fromEntries(clicks) };
    };
    const tidy = Object.entries(drawings).map(([fixture, { signs, rests, missing, accidentals, ...drawing }]) => {
      const { written, drawn, inPlace } = rests;
      return [fixture, { ...row(drawing), missing: missing.length, rests: `${inPlace}/${drawn}/${written}` }];
    });
    console.log(`\n${name}`);
    console.table(Object.fromEntries(tidy));
    console.table(Object.fromEntries(Object.entries(scaled).map(([what, some]) => [what, row(some as never)])));
    const spelled = drawings.spelling?.accidentals ?? [];
    const outside = requests.filter((request) => new URL(request).origin !== origin);
    console.log({
      accidentals: spelled.join() === SPELLING.join() ? "right" : spelled,
      pages,
      likeFresh,
      focusable: access.focusable,
      requests: `${requests.length} across all contexts, ${outside.length} off origin`,
    });
  }
  console.table(results.times);
  console.table(results.files);
} finally {
  await browser.close();
  await server.close();
}
