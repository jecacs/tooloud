import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { type Browser, type Page as BrowserPage, chromium } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Edit, Page, PageRequest } from "../../../apps/desktop/src/session/protocol.ts";
import { startRust } from "../../../apps/desktop/test/rust.ts";
import { cellAt, isStandardBass, type Layout, linesAt, noteAt, placeAt, stringAt } from "../src/index.ts";
import type {} from "./chrome/page.ts";
import { linePiecesOf, linesOf, middleOf, SIGN, signsOf } from "./drawing.ts";
import { pitch, value } from "./scores.ts";

let server: ViteDevServer;
let browser: Browser;
let page: BrowserPage;
let music: Page;

const request: PageRequest = { first: 1, count: 3, step: value("quarter"), staff: null, voice: 1, caret: null };
const openNotes = [
  { string: 4, fret: 0, written: "E2", sounding: "E1", midi: 28, place: -2 },
  { string: 3, fret: 0, written: "A2", sounding: "A1", midi: 33, place: 1 },
  { string: 2, fret: 0, written: "D3", sounding: "D2", midi: 38, place: 4 },
  { string: 1, fret: 0, written: "G3", sounding: "G2", midi: 43, place: 7 },
] as const;
const high = { string: 1, fret: 20, written: "Eb5", sounding: "Eb4", midi: 63, place: 19 };
const notesByBar = [openNotes, [openNotes[0], high], [{ ...openNotes[0], place: -14 }]];

async function bassScore(): Promise<Page> {
  const rust = startRust();
  try {
    let opened = await rust.open("bass4", request);
    const [first, second, third] = opened.score.measures;
    if (!first || !second || !third) throw new Error("Missing three visible bass measures.");
    const staff = opened.staff;
    const apply = async (...edits: Edit[]) => {
      const { session, revision } = opened.score;
      const firstEdit = edits[0];
      const caret = firstEdit && "at" in firstEdit ? { measure: firstEdit.at.measure, onset: "0" } : null;
      const next = await rust.submit(
        { session, expected: revision, operation: randomUUID().replaceAll("-", ""), action: { do: "edit", edits } },
        { ...request, staff, caret },
      );
      if (next.reply.result === "refused") throw new Error(JSON.stringify(next.reply.refusal));
      expect(next.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
      opened = next.page;
    };
    const at = ({ measure, number }: typeof first) => ({ measure, number });
    const stop = (m: typeof first, onset: string, string: number, fret: number): Edit => ({
      do: "insertFret",
      at: { staff, voice: 1, measure: m.measure, onset },
      value: request.step,
      stop: { string, fret },
    });
    await apply(...openNotes.map(({ string, fret }, index) => stop(first, String(index), string, fret)));
    await apply({ do: "setWrittenKey", at: at(second), staff, fifths: -3 });
    await apply({ do: "setWrittenKey", at: at(third), staff, fifths: 2 });
    await apply({ do: "setClef", at: at(third), staff, clef: "treble" });
    await apply(
      stop(second, "0", 4, 0),
      {
        do: "insertWritten",
        at: { staff, voice: 1, measure: second.measure, onset: "3" },
        value: request.step,
        pitch: pitch("Eb5"),
        string: 1,
      },
      stop(third, "0", 4, 0),
    );
    await apply({
      do: "setRepeatSection",
      staff,
      at: at(second),
      section: { kind: "counted", start: 2, end: 2, times: 255 },
    });
    return opened;
  } finally {
    rust.end();
  }
}

beforeAll(async () => {
  music = await bassScore();
  server = await createServer({
    configFile: false,
    root: fileURLToPath(new URL("./chrome", import.meta.url)),
    server: { port: 5400, strictPort: false },
    logLevel: "error",
  });
  await server.listen();
  browser = await chromium.launch({ channel: "chrome" });
  page = await browser.newPage({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 2 });
  await page.goto(server.resolvedUrls?.local[0] ?? "");
  await page.waitForFunction(() => window.lab);
});

afterAll(async () => {
  await browser?.close();
  await server?.close();
});

async function expectPaintedLines(layout: Layout, scale: number) {
  const ys = await page.locator("svg rect[fill='#A5A5A5']").evaluateAll(
    (lines, minimum) => [
      ...new Set(
        lines
          .map((line) => line.getBoundingClientRect())
          .filter(({ width }) => width > minimum)
          .map(({ top }) => top),
      ),
    ],
    36 * scale,
  );
  const expected = new Set<number>();
  for (const { top, gap, count, view } of layout.geometry.lines) {
    const rowCount = view === "staff" ? 5 : 4;
    expect(count).toBe(rowCount);
    for (let i = 0; i < rowCount; i++) expected.add(top + i * gap);
  }
  expect(ys).toHaveLength(expected.size);
  for (const y of expected) expect(Math.min(...ys.map((actual) => Math.abs(actual - y)))).toBeLessThan(scale);
}

test.each([
  [210, 1],
  [210, 1.5],
  [1100, 1],
  [1100, 1.5],
])("paints linked bass positions and repeat counts at %s px and scale %s", async (width, scale) => {
  const { score, staff } = music;
  const part = score.parts[0];
  const bars = part?.staves[0]?.bars;
  if (!bars) throw new Error("Missing bass bars.");
  expect(isStandardBass(part.instrument)).toBe(true);
  expect(bars.map(({ clef, writtenKey }) => [clef, writtenKey])).toEqual([
    ["bassOctaveDown", 0],
    ["bassOctaveDown", -3],
    ["treble", 2],
  ]);
  const layout = await page.evaluate(({ score, width, scale }) => window.lab.show(score, width, scale), {
    score,
    width,
    scale,
  });
  const evidence = process.env.TOO_LOUD_DRAWING_EVIDENCE;
  if (evidence) {
    await page.screenshot({ path: join(evidence, `bass-${width}-${scale}.png`), fullPage: true });
  }
  await expectPaintedLines(layout, scale);
  const signs = signsOf(layout);
  expect(signs.map(({ code }) => code)).toEqual(expect.arrayContaining([0xe064, SIGN.gClef, SIGN.flat, SIGN.sharp]));
  const frets = await page.locator("svg text").evaluateAll((texts) =>
    texts.flatMap((text) => {
      if (!(text instanceof SVGTextElement) || text.style.dominantBaseline !== "middle") return [];
      const bounds = text.getBoundingClientRect();
      return [{ label: text.textContent, x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 }];
    }),
  );
  expect(frets.map(({ label }) => label).sort()).toEqual(["0", "0", "0", "0", "0", "0", "20"]);
  const mark = signs.find(({ code }) => code === 0xe064);
  const start = bars[0];
  if (!mark || !start) throw new Error("Missing octave-down bass clef.");
  const staffLine = linesOf(layout, start.measure, "staff", staff);
  expect((mark.y - staffLine.top) / staffLine.gap).toBeCloseTo(1, 0);

  for (const [index, bar] of bars.entries()) {
    const expected = notesByBar[index];
    if (!expected) throw new Error("Missing expectation for bass measure.");
    const cells = bar.voices.flatMap(({ cells }) => cells.filter((cell) => cell.kind === "notes"));
    expect(cells).toHaveLength(expected.length);
    for (const [i, tone] of expected.entries()) {
      const cell = cells[i];
      const source = cell?.notes[0];
      if (!cell || !source) throw new Error("Missing linked bass note.");
      expect(source).toMatchObject({
        written: pitch(tone.written),
        sounding: pitch(tone.sounding),
        midi: tone.midi,
        stop: { string: tone.string, fret: tone.fret },
      });
      for (const view of ["staff", "tab"] as const) {
        const line = linesOf(layout, bar.measure, view, staff);
        const { x, y } = middleOf(layout, source.note, view);
        expect(noteAt(layout.geometry, x, y)).toMatchObject({ note: source.note, event: cell.event, view });
        expect(linesAt(layout.geometry, x, y)).toBe(line);
        expect(cellAt(layout.geometry, staff, 1, bar.measure, x)).toMatchObject({
          event: cell.event,
          onset: cell.onset,
        });
        if (view === "staff") {
          expect(placeAt(line, y)).toBe(tone.place);
          expect(
            signs.some(
              ({ code, x: sx, y: sy }) =>
                code === SIGN.headBlack && Math.abs(sx - x) < line.gap && Math.abs(sy - y) < line.gap / 2,
            ),
          ).toBe(true);
        } else {
          expect(stringAt(line, y)).toBe(tone.string);
          expect(stringAt(line, line.top + 4 * line.gap)).toBeNull();
          expect(
            frets.some(
              ({ label, x: fx, y: fy }) =>
                label === String(tone.fret) &&
                noteAt(layout.geometry, fx, fy)?.note === source.note &&
                stringAt(line, fy) === tone.string,
            ),
          ).toBe(true);
        }
      }
    }
  }

  const counts = await page
    .locator("svg text")
    .filter({ hasText: /^x255$/ })
    .evaluateAll((marks) => marks.map((mark) => mark.getBoundingClientRect().toJSON() as DOMRect));
  expect(counts).toHaveLength(2);
  const second = bars[1];
  if (!second) throw new Error("Missing counted measure.");
  const staffInRepeat = linesOf(layout, second.measure, "staff", staff);
  const ledgers = linePiecesOf(layout).filter(
    ({ x, y, width }) =>
      x >= staffInRepeat.left &&
      x < staffInRepeat.right &&
      y >= staffInRepeat.top - 5.5 * staffInRepeat.gap &&
      y < staffInRepeat.top &&
      width < 4 * staffInRepeat.gap,
  );
  expect(ledgers).toHaveLength(5);
  const staffCount = [...counts].sort((a, b) => a.top - b.top)[0];
  if (!staffCount) throw new Error("Missing staff repeat count.");
  expect(staffCount.left).toBeGreaterThan(Math.max(...ledgers.map(({ x, width }) => x + width)));
  for (const mark of counts) {
    expect(mark.top).toBeGreaterThanOrEqual(0);
    expect(mark.right).toBeLessThan(layout.width);
    for (const { box } of layout.geometry.notes) {
      expect(
        mark.bottom <= box.y || mark.top >= box.y + box.height || mark.right <= box.x || mark.left >= box.x + box.width,
      ).toBe(true);
    }
  }
});
