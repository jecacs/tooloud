import { fileURLToPath } from "node:url";
import { type Browser, chromium, type Page } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Box, Cell, Layout, ScoreWindow, VoiceFocus } from "../src/contract.ts";
import { restsAt } from "../src/index.ts";
import type {} from "./chrome/page.ts";
import { blank, GUITAR, note, notes, rest, scoreWindow, space, value } from "./scores.ts";

let server: ViteDevServer;
let browser: Browser;
let page: Page;

beforeAll(async () => {
  server = await createServer({
    root: fileURLToPath(new URL("./chrome", import.meta.url)),
    configFile: false,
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

function guitarRests(bars: readonly (readonly (readonly Cell[])[])[]): ScoreWindow {
  const score = scoreWindow(GUITAR, [{ name: "guitar", clef: "trebleOctaveDown", key: 0, bars }]);
  return {
    ...score,
    parts: score.parts.map((part) => ({
      ...part,
      staves: part.staves.map((staff) => ({
        ...staff,
        bars: staff.bars.map((bar) => ({
          ...bar,
          voices: bar.voices.map((slot, index) => ({
            ...slot,
            voice: index > 0 && index === bar.voices.length - 1 ? 4 : slot.voice,
          })),
        })),
      })),
    })),
  };
}

async function painted(score: ScoreWindow, scale: number, focus?: VoiceFocus) {
  const layout = await page.evaluate(([score, scale, focus]) => window.lab.show(score, 520 * scale, scale, focus), [
    score,
    scale,
    focus,
  ] as const);
  // Rasterize each installed SVG sign with the browser's loaded font and its painted baseline.
  const glyphs = await page.evaluate(() => {
    const ratio = devicePixelRatio;
    const margin = 96;
    const pixels = margin * 2 * ratio;
    const canvas = new OffscreenCanvas(pixels, pixels).getContext("2d");
    if (!canvas) throw new Error("Missing browser font canvas.");
    canvas.scale(ratio, ratio);
    return Array.from(document.querySelectorAll("svg text")).flatMap((element) => {
      if (!(element instanceof SVGTextElement) || !/^[\uE4E3-\uE4EA\uE1E7]$/u.test(element.textContent)) return [];
      const group = element.closest('g[class^="b"]')?.getAttribute("class");
      const matrix = element.getScreenCTM();
      if (!group || !matrix) throw new Error("Missing drawn beat or glyph placement.");
      const at = element.getStartPositionOfChar(0).matrixTransform(matrix);
      const style = getComputedStyle(element);
      canvas.font = `${style.fontSize} ${style.fontFamily}`;
      canvas.clearRect(0, 0, margin * 2, margin * 2);
      canvas.fillText(element.textContent, margin, margin);
      const { data } = canvas.getImageData(0, 0, pixels, pixels);
      let left = pixels;
      let top = pixels;
      let right = -1;
      let bottom = -1;
      const ink: { x: number; y: number }[] = [];
      for (let index = 0; index < data.length; index += 4) {
        if ((data[index + 3] ?? 0) < 128) continue;
        const x = (index / 4) % pixels;
        const y = Math.floor(index / (pixels * 4));
        ink.push({ x, y });
        left = Math.min(left, x);
        top = Math.min(top, y);
        right = Math.max(right, x);
        bottom = Math.max(bottom, y);
      }
      const distance = ({ x, y }: { x: number; y: number }) =>
        Math.hypot(x - (left + right) / 2, y - (top + bottom) / 2);
      const interior = ink.reduce(
        (closest, pixel) => (closest && distance(closest) < distance(pixel) ? closest : pixel),
        ink[0],
      );
      if (!interior) throw new Error("The SVG sign produced no painted pixels.");
      const box = {
        x: at.x + left / ratio - margin,
        y: at.y + top / ratio - margin,
        width: (right + 1 - left) / ratio,
        height: (bottom + 1 - top) / ratio,
      };
      return [
        {
          group,
          alpha: Math.round(Number(style.fill.match(/rgba\([^,]+,[^,]+,[^,]+,([^)]+)\)/)?.[1] ?? 1) * 255),
          box,
          code: element.textContent.codePointAt(0),
          baseline: at.y,
          inside: { x: at.x + (interior.x + 0.5) / ratio - margin, y: at.y + (interior.y + 0.5) / ratio - margin },
        },
      ];
    });
  });
  return { layout, glyphs };
}

function expectSameFootprint(issued: Box, drawn: Box) {
  for (const [actual, expected] of [
    [issued.x, drawn.x],
    [issued.y, drawn.y],
    [issued.x + issued.width, drawn.x + drawn.width],
    [issued.y + issued.height, drawn.y + drawn.height],
  ] as const) {
    expect(Math.abs(actual - expected)).toBeLessThan(1.35);
  }
}

function restCell({ geometry }: Layout, event: string) {
  const cell = geometry.cells.find((cell) => cell.event === event);
  if (!cell?.restInk?.length) throw new Error(`Missing owned rest ink for ${event}.`);
  return cell;
}

const lengths = [
  "whole",
  "half",
  "quarter",
  "eighth",
  "sixteenth",
  "thirtySecond",
  "sixtyFourth",
  "hundredTwentyEighth",
] as const;

test.each([0.75, 1.25, 2.5])("the visible body and dots match sparse rest ownership at scale %s", async (scale) => {
  const score = guitarRests(
    lengths.map((base, index) => {
      const written = value(base, index % 3, index % 2 ? { actual: 3, normal: 2 } : null);
      return [[space("0", written)], [rest(base, "0", written)]];
    }),
  );
  const withRoom = { ...score, measures: score.measures.map((bar) => ({ ...bar, meter: { beats: 8, unit: 4 } })) };
  const { layout, glyphs } = await painted(withRoom, scale);
  expect(
    new Set(layout.geometry.lines.filter(({ view }) => view === "staff").map(({ top }) => top)).size,
  ).toBeGreaterThan(1);
  expect(glyphs.filter(({ code }) => code !== 0xe1e7)).toHaveLength(lengths.length);
  for (const [index, base] of lengths.entries()) {
    const cell = restCell(layout, base);
    const marks = cell.restInk ?? [];
    const body = glyphs.find(({ code }) => code === 0xe4e3 + index);
    if (!body) throw new Error(`Missing painted ${base} rest.`);
    const dots = glyphs.filter(({ group, code }) => group === body.group && code === 0xe1e7);
    expect(cell.voice).toBe(4);
    expect(dots).toHaveLength(index % 3);
    expect(marks).toHaveLength(1 + dots.length);
    expect(marks.every(({ view }) => view === "staff")).toBe(true);
    const measured = [body, ...dots].sort((a, b) => a.box.x - b.box.x);
    const issued = [...marks].sort((a, b) => a.box.x - b.box.x);
    for (const [i, mark] of issued.entries()) {
      const match = measured[i];
      if (!match) throw new Error("Missing measured rest sign.");
      expectSameFootprint(mark.box, match.box);
      const { y, height } = match.box;
      expect(restsAt(layout.geometry, match.inside.x, match.inside.y)).toContainEqual({ cell, view: "staff" });
      expect(restsAt(layout.geometry, match.inside.x, y + height + 3)).not.toContainEqual({ cell, view: "staff" });
    }
  }
  expect(layout.geometry.cells.filter((cell) => cell.event === null).every(({ restInk }) => !restInk)).toBe(true);
});

test("one drawn rest can belong to two explicit voices, while unequal and displaced signs keep their own ink", async () => {
  const quarter = value("quarter");
  const half = value("half");
  const atStart = (event: string) => [rest(event, "0", quarter), ...blank().slice(1)];
  const score = guitarRests([
    [blank(), atStart("shared-2"), atStart("shared-4")],
    [atStart("quarter-1"), blank(), [rest("half-4", "0", half), space("2", half)]],
    [
      [notes("note-1", "0", quarter, note("B4", "B4", { string: 2, fret: 0 })), ...blank().slice(1)],
      blank(),
      [rest("displaced-4", "0", value("quarter", 2)), space("7/4", value("sixteenth")), space("2", half)],
    ],
    [
      [rest("straight-1", "0", quarter)],
      blank(),
      [rest("triplet-4", "0", value("quarter", 1, { actual: 3, normal: 2 }))],
    ],
    [blank(), blank(), blank()],
  ]);
  const { layout, glyphs } = await painted(score, 1.25);
  expect(glyphs.filter(({ code }) => code !== 0xe1e7)).toHaveLength(5);
  for (const [first, second] of [
    ["shared-2", "shared-4"],
    ["straight-1", "triplet-4"],
  ] as const) {
    const a = restCell(layout, first);
    const b = restCell(layout, second);
    expect(b.voice).toBe(4);
    expect(a.restInk).toEqual(b.restInk);
    const box = a.restInk?.[0]?.box;
    if (!box) throw new Error("Missing the shared rest footprint.");
    expect(
      restsAt(layout.geometry, box.x + box.width / 2, box.y + box.height / 2).map(({ cell }) => cell.event),
    ).toEqual([first, second]);
  }
  expect(restCell(layout, "quarter-1").restInk).not.toEqual(restCell(layout, "half-4").restInk);

  const positionOf = (event: string) => {
    const cell = restCell(layout, event);
    const line = layout.geometry.lines.find(({ view, measure }) => view === "staff" && measure === cell.measure);
    const body = cell.restInk?.[0]?.box;
    if (!line || !body) throw new Error("Missing rest or its staff line.");
    const actual = glyphs.find(
      ({ box, code }) => code === 0xe4e5 && Math.abs(box.x - body.x) < 1.35 && Math.abs(box.y - body.y) < 1.35,
    );
    if (!actual) throw new Error("The owned rest box missed its printed body.");
    return { cell, offset: (actual.baseline - line.top) / line.gap };
  };
  const ordinary = positionOf("quarter-1");
  const displaced = positionOf("displaced-4");
  expect(displaced.cell.restInk).toHaveLength(3);
  expect(Math.abs(displaced.offset - ordinary.offset)).toBeGreaterThan(1);
  expect(layout.geometry.cells.every(({ event, restInk }) => event !== "note-1" || !restInk)).toBe(true);
});

test("painted coalesced rest bodies and dots share emphasis without including distinct rests", async () => {
  const dotted = value("quarter", 2);
  const score = guitarRests([
    [blank(), [rest("shared 2", "0", dotted)], [rest("shared 4", "0", dotted)]],
    [[rest("active half", "0", value("half"))], blank(), [rest("distinct 4", "0", dotted)]],
  ]);
  const neutral = await painted(score, 1.25);
  const black = 255;
  const gray = 105;
  for (const voice of [1, 4]) {
    const { layout, glyphs } = await painted(score, 1.25, { staff: "guitar", voice });
    expect(layout.geometry).toEqual(neutral.layout.geometry);
    expect(layout.pieces.map(({ box }) => box)).toEqual(neutral.layout.pieces.map(({ box }) => box));
    expect(glyphs.filter(({ code }) => code !== 0xe1e7)).toHaveLength(3);
    expect(restCell(layout, "active half").restInk).not.toEqual(restCell(layout, "distinct 4").restInk);
    for (const [event, symbol, fill] of [
      ["shared 2", 0xe4e5, voice === 1 ? gray : black],
      ["active half", 0xe4e4, voice === 1 ? black : gray],
      ["distinct 4", 0xe4e5, voice === 1 ? gray : black],
    ] as const) {
      const cell = restCell(layout, event);
      const body = cell.restInk?.[0]?.box;
      if (!body) throw new Error("Missing measured rest body.");
      const actual = glyphs.find(
        ({ box, code }) => code === symbol && Math.abs(box.x - body.x) < 1.35 && Math.abs(box.y - body.y) < 1.35,
      );
      if (!actual) throw new Error(`Missing painted body for ${event}.`);
      const group = glyphs.filter((glyph) => glyph.group === actual.group);
      expect(group.map(({ alpha }) => alpha)).toEqual(event === "active half" ? [fill] : [fill, fill, fill]);
      const { x, y } = actual.inside;
      const hits = restsAt(layout.geometry, x, y).map(({ cell }) => cell.event);
      expect(hits).toEqual(restsAt(neutral.layout.geometry, x, y).map(({ cell }) => cell.event));
      if (event === "shared 2") expect(hits).toEqual(["shared 2", "shared 4"]);
      else expect(hits).toContain(event);
    }
  }
});
