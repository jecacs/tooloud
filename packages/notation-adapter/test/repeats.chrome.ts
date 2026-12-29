import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { type Browser, chromium, type Page } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Bend, Layout, RepeatSection, ScoreWindow } from "../src/contract.ts";
import { cellAt, noteAt, stringAt } from "../src/index.ts";
import type {} from "./chrome/page.ts";
import { linePiecesOf, linesOf, middleOf, SIGN, signsOf, textsOf } from "./drawing.ts";
import { GUITAR, guitar, note, notes, pitch, scoreWindow, space, value } from "./scores.ts";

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
  page = await browser.newPage({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 2 });
  await page.goto(server.resolvedUrls?.local[0] ?? "");
  await page.waitForFunction(() => window.lab);
});

afterAll(async () => {
  await browser?.close();
  await server?.close();
});

function show(score: ScoreWindow, width: number, scale = 1) {
  return page.evaluate(({ score, width, scale }) => window.lab.show(score, width, scale), { score, width, scale });
}

const music = guitar(
  [notes("a", "0", value("whole"), note("body", "G5", { string: 1, fret: 3 }))],
  [notes("b", "0", value("whole"), note("first", "B4", { string: 2, fret: 0 }))],
  [notes("c", "0", value("whole"), note("second", "A4", { string: 3, fret: 2 }))],
  [notes("d", "0", value("whole"), note("next", "F5", { string: 1, fret: 1 }))],
);

const views = ["staff", "tab"] as const;
const dotsOf = (layout: Layout) => signsOf(layout).filter(({ code }) => code === 0xe044);
const labelsOf = (layout: Layout) => textsOf(layout).map(({ text }) => text.trim());

function expectLinked(layout: Layout, staff: string, bar: number, name: string, event: string, string: number) {
  for (const view of views) {
    const { x, y } = middleOf(layout, name, view);
    expect(noteAt(layout.geometry, x, y)).toMatchObject({ note: name, view });
    const line = linesOf(layout, `m${bar}`, view, staff);
    expect(cellAt(layout.geometry, staff, 1, line.measure, x)).toMatchObject({ event });
    if (view === "tab") expect(stringAt(line, y)).toBe(string);
  }
}

function expectDotPairs(layout: Layout, staff: string, bar: number, starts: boolean, ends: boolean) {
  for (const view of views) {
    const line = linesOf(layout, `m${bar}`, view, staff);
    const dots = dotsOf(layout).filter(
      ({ x, y }) => x >= line.left && x < line.right && y > line.top && y < line.top + line.gap * (line.count - 1),
    );
    expect(dots).toHaveLength(2 * (Number(starts) + Number(ends)));
    expect(dots.filter(({ x }) => x - line.left < line.gap * 2.4)).toHaveLength(starts ? 2 : 0);
    expect(dots.filter(({ x }) => line.right - x < line.gap * 2.4)).toHaveLength(ends ? 2 : 0);
  }
}

function endingGroups() {
  return page.locator("svg g:is(.tl-ending-1,.tl-ending-2)");
}

function brackets() {
  return endingGroups().evaluateAll((groups) =>
    groups.map((group) => {
      const path = group.querySelector("path");
      if (!(path instanceof SVGPathElement)) throw new Error("Missing bracket path.");
      const matrix = path.getScreenCTM();
      if (!matrix) throw new Error("Missing bracket coordinates.");
      const first = path.getPointAtLength(0).matrixTransform(matrix);
      const end = path.getPointAtLength(path.getTotalLength()).matrixTransform(matrix);
      const ink = path.getBoundingClientRect();
      const label = group.querySelector("text")?.getBoundingClientRect();
      return {
        pass: group.classList.contains("tl-ending-1") ? 1 : 2,
        text: group.textContent?.trim() ?? "",
        left: first.x,
        right: end.x,
        top: ink.top,
        bottom: Math.max(ink.bottom, label?.bottom ?? ink.bottom),
        starts: first.y > ink.top + 6,
        ends: end.y > ink.top + 6,
        labelRight: label?.right ?? first.x,
      };
    }),
  );
}

function expectBracketAt(
  mark: Awaited<ReturnType<typeof brackets>>[number],
  layout: Layout,
  bar: number,
  staff: string,
) {
  const line = linesOf(layout, `m${bar}`, "staff", staff);
  expect(Math.abs(mark.left - line.left)).toBeLessThan(8);
  expect(Math.abs(mark.right - line.right)).toBeLessThan(16);
  expect(mark.labelRight).toBeLessThan(mark.right);
  expect(mark.top).toBeGreaterThanOrEqual(0);
  const event = layout.geometry.cells.find(
    ({ measure, staff: own }) => measure === line.measure && own === staff,
  )?.event;
  const note = layout.geometry.notes.find(({ view, event: own }) => view === "staff" && own === event);
  expect(mark.bottom).toBeLessThan(note?.box.y ?? line.top);
}

async function expectPaintedBrackets() {
  const group = endingGroups().first();
  const box = await group.boundingBox();
  if (!box) throw new Error("Missing painted bracket bounds.");
  const clip = {
    x: Math.floor(box.x) - 1,
    y: Math.floor(box.y) - 1,
    width: Math.ceil(box.width) + 4,
    height: Math.ceil(box.height) + 4,
  };
  const visible = await page.screenshot({ clip });
  await group.evaluate((element) => element.setAttribute("visibility", "hidden"));
  const hidden = await page.screenshot({ clip });
  expect(visible.equals(hidden)).toBe(false);
  await group.evaluate((element) => element.removeAttribute("visibility"));
}

test("engraves adjacent ending and one-bar repeat signs on the linked written score", async () => {
  const score = {
    ...music,
    repeatSections: [
      { kind: "alternate", start: 1, first: 2, second: 3, last: 3 },
      { kind: "counted", start: 4, end: 4, times: 255 },
    ] as const,
    repeatEditing: true,
    nonlinearForm: "repeat",
  } as const;
  const layout = await show(score, 1160);
  if (evidence) await page.screenshot({ path: join(evidence, "repeats-wide.png"), fullPage: true });
  expect(dotsOf(layout)).toHaveLength(16);
  expectDotPairs(layout, "guitar", 1, true, false);
  expectDotPairs(layout, "guitar", 2, false, true);
  expectDotPairs(layout, "guitar", 3, false, false);
  expectDotPairs(layout, "guitar", 4, true, true);
  expectLinked(layout, "guitar", 1, "body", "a", 1);
  expectLinked(layout, "guitar", 2, "first", "b", 2);
  expectLinked(layout, "guitar", 3, "second", "c", 3);
  expectLinked(layout, "guitar", 4, "next", "d", 1);
  expect(labelsOf(layout).filter((text) => text === "x255")).toHaveLength(2);
  const marks = await brackets();
  expect(marks.map(({ pass, text, starts, ends }) => [pass, text, starts, ends])).toEqual([
    [1, "1.", true, true],
    [2, "2.", true, true],
  ]);
  for (const mark of marks) expectBracketAt(mark, layout, mark.pass + 1, "guitar");
  await expectPaintedBrackets();

  const linear = await show(music, 1160);
  expect(dotsOf(linear)).toEqual([]);
  expect(await brackets()).toEqual([]);
  expect(labelsOf(linear)).not.toContain("x255");
  for (const candidate of [layout, linear]) {
    const signs = signsOf(candidate).map(({ code }) => code);
    expect(signs).toContain(SIGN.gClef8vb);
    expect(signs).toContain(SIGN.sharp);
    expect(signs).toContain(SIGN.natural);
    expect(candidate.geometry.notes).toHaveLength(8);
  }
});

const bend: Bend = [
  [0, 0],
  [75, 4],
  [100, 4],
];

function continued(first: number, last: number, repeatSections: readonly RepeatSection[]): ScoreWindow {
  const parts = ["lead", "rhythm"].map((name) => {
    const bars = Array.from({ length: last - first + 1 }, (_, index) => {
      const number = first + index;
      const tone = {
        ...note(`${name}-${number}`, "F#5", { string: 1, fret: 2 }),
        sounding: pitch("F#4"),
        midi: 66,
        ...(number === 17 ? { bend } : {}),
      };
      return [[notes(`${name}-event-${number}`, "0", value("quarter"), tone), space("1", value("half", 1))]];
    });
    const { parts } = scoreWindow(GUITAR, [{ name, clef: "trebleOctaveDown", key: 1, bars }], {
      first,
      measureCount: 22,
    });
    const part = parts[0];
    if (!part) throw new Error("Missing test part.");
    return { ...part, part: name };
  });
  const measures = Array.from({ length: last - first + 1 }, (_, index) => ({
    measure: `m${first + index}`,
    number: first + index,
    meter: { beats: 4, unit: 4 },
    ...(first + index === 17 ? { section: "Bridge" } : {}),
  }));
  return { ...music, parts, measures, measureCount: 22, nonlinearForm: "repeat", repeatSections };
}

test("shows a multi-bar ending continuing from bar 16 onto bar 17 and across compact systems", async () => {
  const group = { kind: "alternate", start: 13, first: 15, second: 19, last: 21 } as const;
  const before = await show(continued(13, 16, [group]), 840);
  if (evidence) await page.screenshot({ path: join(evidence, "repeats-page16.png"), fullPage: true });
  const beforeMarks = await brackets();
  expect(beforeMarks.map(({ pass, text, starts, ends }) => [pass, text, starts, ends])).toEqual([
    [1, "1.", true, false],
    [1, "", false, false],
  ]);
  for (const [index, mark] of beforeMarks.entries()) expectBracketAt(mark, before, 15 + index, "lead");
  expect(beforeMarks[0]?.right).toBeCloseTo(beforeMarks[1]?.left ?? Infinity, 0);

  const after = await show(continued(17, 22, [group, { kind: "counted", start: 22, end: 22, times: 3 }]), 345, 1.25);
  if (evidence) await page.screenshot({ path: join(evidence, "repeats-page17.png"), fullPage: true });
  const afterMarks = await brackets();
  expect(afterMarks.map(({ pass, text, starts, ends }) => [pass, text, starts, ends])).toEqual([
    [1, "1. (cont.)", false, false],
    [1, "1. (cont.)", false, true],
    [2, "2.", true, false],
    [2, "2. (cont.)", false, false],
    [2, "2. (cont.)", false, true],
  ]);
  for (const [index, mark] of afterMarks.entries()) {
    expectBracketAt(mark, after, 17 + index, "lead");
    if (index > 0) expect(mark.top).toBeGreaterThan(afterMarks[index - 1]?.bottom ?? Infinity);
  }

  expect(labelsOf(before)).toContain("13");
  for (const number of [17, 18, 19, 20, 21, 22]) expect(labelsOf(after)).toContain(String(number));
  expect(labelsOf(after)).toContain("Bridge");
  expect(labelsOf(after).filter((text) => text === "x3")).toHaveLength(4);
  expect(await page.locator('g[data-bend="lead-17"], g[data-bend="rhythm-17"]').count()).toBe(4);
  expect(dotsOf(before)).toHaveLength(8);
  expect(dotsOf(after)).toHaveLength(24);
  for (const staff of ["lead", "rhythm"]) {
    expectDotPairs(before, staff, 13, true, false);
    expectDotPairs(after, staff, 17, false, false);
    expectDotPairs(after, staff, 18, false, true);
    expectDotPairs(after, staff, 21, false, false);
    expectDotPairs(after, staff, 22, true, true);
    for (const bar of [17, 18, 19, 20, 21, 22]) {
      expectLinked(after, staff, bar, `${staff}-${bar}`, `${staff}-event-${bar}`, 1);
    }
  }
  await expectPaintedBrackets();
});

test("keeps the common body continuous across 16–17 without a false start or ending", async () => {
  const group = { kind: "alternate", start: 16, first: 18, second: 20, last: 21 } as const;
  const left = await show(continued(16, 16, [group]), 840);
  expect(await brackets()).toEqual([]);
  expectDotPairs(left, "lead", 16, true, false);

  const right = await show(continued(17, 21, [group]), 1160);
  expectDotPairs(right, "lead", 17, false, false);
  expectDotPairs(right, "lead", 19, false, true);
  expectLinked(right, "lead", 17, "lead-17", "lead-event-17", 1);
  expect((await brackets()).map(({ pass, text }) => [pass, text])).toEqual([
    [1, "1."],
    [1, ""],
    [2, "2."],
    [2, ""],
  ]);
});

test.each([
  [1160, 1],
  [210, 1],
  [210, 1.5],
])("keeps adjacent x255 counts and a section label legible at %s px and scale %s", async (width, scale) => {
  const bar = (name: string) => [
    notes(`${name}-head`, "0", value("half", 1), note(`${name}-low`, "G3", { string: 6, fret: 3 })),
    notes(`${name}-tail`, "3", value("quarter"), note(`${name}-high`, "D7", { string: 1, fret: 22 })),
  ];
  const base = guitar(bar("one"), bar("two"));
  const score: ScoreWindow = {
    ...base,
    measures: base.measures.map((head) => (head.number === 2 ? { ...head, section: "Bridge" } : head)),
    nonlinearForm: "repeat",
    repeatSections: [
      { kind: "counted", start: 1, end: 1, times: 255 },
      { kind: "counted", start: 2, end: 2, times: 255 },
    ],
  };
  const layout = await show(score, width, scale);
  if (evidence) await page.screenshot({ path: join(evidence, `repeats-counts-${width}-${scale}.png`), fullPage: true });
  expect(labelsOf(layout)).toContain("Bridge");
  const marks = await page
    .locator("svg text")
    .evaluateAll((texts) =>
      texts
        .filter((text) => ["Bridge", "x255"].includes(text.textContent.trim()))
        .map((text) => ({ text: text.textContent, ...text.getBoundingClientRect().toJSON() })),
    );
  const heading = marks.find(({ text }) => text === "Bridge");
  if (!heading) throw new Error("Missing printed section heading.");
  const counts = marks.filter(({ text }) => text === "x255");
  expect(counts).toHaveLength(4);
  for (const [index, name] of ["one", "two"].entries()) {
    expectDotPairs(layout, "guitar", index + 1, true, true);
    expectLinked(layout, "guitar", index + 1, `${name}-high`, `${name}-tail`, 1);
    for (const view of views) {
      const line = linesOf(layout, `m${index + 1}`, view);
      const last = layout.geometry.notes.find(({ note, view: own }) => note === `${name}-high` && own === view);
      const count = counts.find(
        ({ right, left, bottom }) =>
          right < line.right && left > line.left && Math.abs(line.top - bottom) < line.gap * 2,
      );
      if (!count || !last) throw new Error(`Missing count or tail on ${view} ${line.measure}.`);
      expect(count.left).toBeGreaterThan(last.box.x + last.box.width);
      if (view === "staff") {
        const ledgers = linePiecesOf(layout).filter(({ x, y, width }) => {
          return (
            width < line.gap * 4 &&
            x <= last.box.x + last.box.width &&
            x + width >= last.box.x &&
            y >= last.box.y &&
            y < line.top
          );
        });
        expect(ledgers.length).toBeGreaterThan(3);
        expect(count.left).toBeGreaterThan(Math.max(...ledgers.map(({ x, width }) => x + width)));
      }
    }
  }
  for (const mark of counts) {
    expect(mark.width).toBeGreaterThan(20 * scale);
    expect(mark.right).toBeLessThan(layout.width);
    expect(mark.top).toBeGreaterThanOrEqual(0);
    for (const { box } of layout.geometry.notes) {
      expect(
        mark.bottom <= box.y || mark.top >= box.y + box.height || mark.left >= box.x + box.width || mark.right <= box.x,
      ).toBe(true);
    }
    expect(
      mark.bottom <= heading.top ||
        mark.top >= heading.bottom ||
        mark.left >= heading.right ||
        mark.right <= heading.left,
    ).toBe(true);
  }
});
