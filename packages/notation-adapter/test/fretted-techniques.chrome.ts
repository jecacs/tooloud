import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { type Browser, chromium, type Page } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Box, Layout, NoteBox } from "../src/contract.ts";
import { noteAt } from "../src/index.ts";
import type {} from "./chrome/page.ts";
import { ghost, markedLabels, natural, techniqueScore } from "./fretted-technique-score.ts";
import { GUITAR, guitar, note, notes, scoreWindow, value } from "./scores.ts";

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

test.each([
  [320, 1],
  [760, 1.5],
])("paints and hits the owned ink at width %s and scale %s", async (width, scale) => {
  const score = techniqueScore();
  const layout = await page.evaluate(
    ({ score, width, scale }) => window.lab.show(score, width, scale, { staff: "guitar", voice: 4 }),
    { score, width, scale },
  );
  await page.setViewportSize({ width: Math.ceil(layout.width), height: Math.ceil(layout.height) });
  await capture(`up-${width}-${scale}`);
  await expectStemAttachments(layout, scale);
  const [, up] = await stemRects(scale);
  if (!up) throw new Error("Missing up stem");
  await expectGhostBrackets(ghostHead(layout), scale, up);
  const names = layout.geometry.notes;
  const ink = await page.evaluate((names) => {
    // Group ownership comes from the live renderer. Establish the individual glyph's actual x/y independently of its hit box.
    const heads = [...document.querySelectorAll<SVGGElement>('g[class^="tl-head-"]')];
    const labels = [...document.querySelectorAll<SVGTextElement>("svg text")].filter(
      (label) => label.style.dominantBaseline === "middle",
    );
    for (const svg of document.querySelectorAll("svg")) svg.style.visibility = "hidden";
    for (const node of [...heads, ...labels]) node.style.visibility = "visible";
    return {
      heads: heads.map((group) => {
        const body = group.querySelector<SVGTextElement>("text");
        if (!body) throw new Error("Missing printed notehead");
        const origin = new DOMPoint().matrixTransform(body.getScreenCTM() ?? undefined);
        const expected = names.find(
          ({ view, box }) =>
            view === "staff" &&
            origin.x >= box.x - 0.1 &&
            origin.x < box.x + box.width &&
            origin.y >= box.y &&
            origin.y <= box.y + box.height,
        );
        return {
          name: expected?.note,
          glyphs: [...group.querySelectorAll("text")].map((elem) => elem.textContent),
          parentheses: group.querySelectorAll("path").length,
          origin: { x: origin.x, y: origin.y },
        };
      }),
      labels: labels.map((label) => {
        const box = label.getBoundingClientRect();
        const origin = new DOMPoint(label.x.baseVal[0]?.value ?? 0, label.y.baseVal[0]?.value ?? 0).matrixTransform(
          label.getScreenCTM() ?? undefined,
        );
        return { label: label.textContent, x: box.x + box.width / 2, y: origin.y, left: box.x, right: box.right };
      }),
    };
  }, names);
  expect(ink.labels.some(({ label }) => /^-\d+$/.test(label))).toBe(false);
  expect(
    ink.heads.filter(({ parentheses }) => parentheses > 0).map(({ name, parentheses }) => [name, parentheses]),
  ).toEqual([["ghost", 2]]);
  for (const [name, glyphs] of [
    ["natural", ["\uE0DC"]],
    ["artificial", ["\uE0A4", "\uE0DE"]],
    ["eighth strokes", ["\uE0A4", "\uE220"]],
    ["sixteenth strokes", ["\uE0A4", "\uE221"]],
    ["thirty-second strokes", ["\uE0A4", "\uE222"]],
    ["plain", ["\uE0A4"]],
  ]) {
    expect(ink.heads.find((head) => head.name === name)?.glyphs, String(name)).toEqual(glyphs);
  }
  const png = (await page.screenshot()).toString("base64");
  const painted = await page.evaluate(
    async ({ png, boxes }) => {
      const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${png}`)).blob());
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height).getContext("2d");
      if (!canvas) throw new Error("Missing pixel canvas");
      canvas.drawImage(bitmap, 0, 0);
      bitmap.close();
      return boxes.map((box) => {
        const ratio = devicePixelRatio;
        const { data } = canvas.getImageData(
          Math.ceil(box.x * ratio),
          Math.ceil(box.y * ratio),
          Math.floor(box.width * ratio),
          Math.floor(box.height * ratio),
        );
        let count = 0;
        for (let index = 0; index < data.length; index += 4) {
          if ((data[index] ?? 255) < 215) count++;
        }
        return count;
      });
    },
    { png, boxes: names.map(({ box }) => box satisfies Box) },
  );
  for (const [name, label, event] of markedLabels) {
    const tab = ink.labels.find((row) => row.label === label);
    if (!tab) throw new Error(`Missing printed ${label}`);
    const tabHit = noteAt(layout.geometry, tab.x, tab.y);
    expect(tabHit).toMatchObject({ note: name, event, view: "tab" });
    const tabBox = tabHit?.box;
    expect(tab.left).toBeGreaterThanOrEqual((tabBox?.x ?? 0) - 0.5);
    expect(tab.right).toBeLessThanOrEqual((tabBox?.x ?? 0) + (tabBox?.width ?? 0) + 0.5);
    const staff = ink.heads.find((head) => head.name === name);
    if (!staff) throw new Error(`Missing printed ${name} head`);
    expect(noteAt(layout.geometry, staff.origin.x + 2 * scale, staff.origin.y)).toMatchObject({
      note: name,
      event,
      view: "staff",
    });
    for (const view of ["tab", "staff"] as const) {
      expect(
        painted[names.findIndex((box) => box.note === name && box.view === view)],
        `${name} in ${view}`,
      ).toBeGreaterThan(10);
    }
  }
  expect(layout.geometry.cells.some(({ voice, event }) => voice === 4 && event === "lower")).toBe(true);
});

async function capture(name: string) {
  const evidence = process.env.TOO_LOUD_TECHNIQUE_EVIDENCE;
  if (!evidence) return;
  const prefix = process.env.TOO_LOUD_TECHNIQUE_CAPTURE ?? "technique";
  await page.screenshot({ path: join(evidence, `${prefix}-${name}.png`) });
}

function ghostHead(layout: Layout): NoteBox {
  const head = layout.geometry.notes.find(({ note, view }) => note === ghost.note && view === "staff");
  if (!head) throw new Error("Missing staff Ghost head");
  return head;
}

interface PaintedStem extends Box {
  readonly color: string;
}

/** Photograph the real arcs and their own junction separately, then check the complete engraving. */
async function expectGhostBrackets({ box }: NoteBox, scale: number, stem?: PaintedStem) {
  const full = (await page.screenshot()).toString("base64");
  const span = await page.evaluate(
    ({ box, stem }) => {
      const center = box.y + box.height / 2;
      const group = [...document.querySelectorAll<SVGGElement>('g[class^="tl-head-"]')].find((g) => {
        const head = g.querySelector("text");
        if (!head) return false;
        const { x, y } = new DOMPoint().matrixTransform(head.getScreenCTM() ?? undefined);
        return x >= box.x && x < box.x + box.width && Math.abs(y - center) < 0.05;
      });
      const pair = [...(group?.querySelectorAll("path") ?? [])].sort(
        (a, b) => a.getBoundingClientRect().x - b.getBoundingClientRect().x,
      );
      const [left, right] = pair;
      if (!left || !right || pair.length !== 2) throw new Error("Expected separate left and right Ghost brackets");
      const arcs = [left, right].map((path) => {
        const { x, y, width, height } = path.getBoundingClientRect();
        return { x, y, width, height };
      });
      if (stem) {
        const incoming = stem.x + stem.width / 2 < box.x + box.width / 2 ? 0 : 1;
        const arc = arcs[incoming];
        if (!arc) throw new Error("Missing incoming arc");
        const junction = [...document.querySelectorAll<SVGRectElement>("svg rect")].find((rect) => {
          const { x, y, height, right } = rect.getBoundingClientRect();
          return (
            getComputedStyle(rect).fill === stem.color &&
            Math.abs(height - stem.width) < 0.05 &&
            Math.abs(y + height / 2 - center) < 0.05 &&
            x < arc.x &&
            right > arc.x + arc.width &&
            x <= stem.x + stem.width + 0.05 &&
            right >= stem.x - 0.05
          );
        });
        if (!junction) throw new Error("Expected a real stem junction across the bracket's column");
        junction.dataset.ghostTestJunction = "";
      }
      for (const svg of document.querySelectorAll("svg")) svg.style.visibility = "hidden";
      for (const path of pair) {
        path.dataset.ghostTestArc = "";
        path.style.visibility = "visible";
      }
      return { arcs, center };
    },
    { box, stem },
  );
  const brackets = (await page.screenshot()).toString("base64");
  let junction: string | undefined;
  if (stem) {
    await page.evaluate(() => {
      for (const arc of document.querySelectorAll<SVGElement>("[data-ghost-test-arc]")) arc.style.visibility = "";
      const joint = document.querySelector<SVGRectElement>("[data-ghost-test-junction]");
      if (!joint) throw new Error("Missing isolated junction");
      joint.style.visibility = "visible";
    });
    junction = (await page.screenshot()).toString("base64");
  }
  await page.evaluate(() => {
    for (const node of document.querySelectorAll<SVGElement>(
      "svg, [data-ghost-test-arc], [data-ghost-test-junction]",
    )) {
      node.style.visibility = "";
      delete node.dataset.ghostTestArc;
      delete node.dataset.ghostTestJunction;
    }
  });
  const pixels = await page.evaluate(
    async ({ full, brackets, junction, span, scale, stem }) => {
      const ratio = devicePixelRatio;
      const [opening, closing] = span.arcs;
      if (!opening || !closing) throw new Error("Missing brackets");
      const length = closing.x + closing.width - opening.x;
      const left = Math.floor((opening.x - scale) * ratio);
      const top = Math.floor((span.center - 6 * scale) * ratio);
      const width = Math.ceil((length + 3 * scale) * ratio);
      const height = Math.ceil(12 * scale * ratio);
      const load = async (png: string) => {
        const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${png}`)).blob());
        const canvas = new OffscreenCanvas(width, height).getContext("2d");
        if (!canvas) throw new Error("Missing pixel canvas");
        canvas.drawImage(bitmap, -left, -top);
        bitmap.close();
        return canvas.getImageData(0, 0, width, height).data;
      };
      const [plain, arcs, stroke] = await Promise.all([
        load(full),
        load(brackets),
        junction ? load(junction) : undefined,
      ]);
      const dark = (data: Uint8ClampedArray, at: number) => (data[at] ?? 255) < 224;
      const middle = (stem?.width ?? scale) / 2 + scale * 0.25;
      return span.arcs.map((arc) => {
        const ink = { above: 0, below: 0, middle: 0, collision: 0, junction: 0, visibleEnds: 0, visibleJunction: 0 };
        for (let y = 0; y < height; y++) {
          const dy = (y + top + 0.5) / ratio - span.center;
          for (let x = 0; x < width; x++) {
            const cssX = (x + left + 0.5) / ratio;
            if (cssX < arc.x - scale / 2 || cssX > arc.x + arc.width + scale / 2) continue;
            const at = (y * width + x) * 4;
            if (dark(arcs, at)) {
              if (Math.abs(dy) <= middle) ink.middle++;
              else {
                if (dy < 0) ink.above++;
                else ink.below++;
                if (dark(plain, at)) ink.visibleEnds++;
              }
              if (stroke && dark(stroke, at)) ink.collision++;
            }
            if (stroke && dark(stroke, at)) {
              ink.junction++;
              if (dark(plain, at)) ink.visibleJunction++;
            }
          }
        }
        return ink;
      });
    },
    { full, brackets, junction, span, scale, stem },
  );
  const incoming = stem ? (stem.x + stem.width / 2 < box.x + box.width / 2 ? 0 : 1) : -1;
  for (const [side, ink] of pixels.entries()) {
    const where = side === 0 ? "left arc" : "right arc";
    expect(ink.above, `${where} upper end`).toBeGreaterThan(3);
    expect(ink.below, `${where} lower end`).toBeGreaterThan(3);
    expect(ink.visibleEnds, `${where} remains visible in full engraving`).toBe(ink.above + ink.below);
    if (side === incoming) {
      expect(ink.junction, `painted junction across ${where}`).toBeGreaterThan(3);
      expect(ink.visibleJunction, "junction in full engraving").toBe(ink.junction);
      expect.soft(ink.collision, `junction merges with ${where}`).toBe(0);
      expect.soft(ink.middle, `${where} requires breathing room near the junction`).toBe(0);
    } else {
      expect(ink.junction, `no junction at ${where}`).toBe(0);
      expect(ink.middle, `${where} must stay uncut`).toBeGreaterThan(3);
    }
  }
}

interface StemProof {
  readonly name: string;
  readonly box: Box;
  readonly color: string;
  readonly shape: Box;
}

/** Read native vertical stem geometry, independently of any added junction or note hit rectangle. */
async function stemRects(scale: number) {
  return page.evaluate((scale) => {
    const boxOf = ({ x, y, width, height }: DOMRect): Box => ({ x, y, width, height });
    const stems = [...document.querySelectorAll<SVGRectElement>("svg rect")].flatMap((rect) => {
      const shape = boxOf(rect.getBoundingClientRect());
      const color = getComputedStyle(rect).fill;
      return /^rgba?\(0, 0, 0(?:, [\d.]+)?\)$/.test(color) &&
        shape.width >= 0.75 * scale &&
        shape.width <= 1.5 * scale &&
        shape.height >= 20 * scale
        ? [{ ...shape, color }]
        : [];
    });
    return stems.sort((left, right) => left.x - right.x);
  }, scale);
}

async function expectStemAttachments(layout: Layout, scale: number) {
  const [down, up, neighbor, ...extra] = await stemRects(scale);
  expect(extra).toEqual([]);
  if (!down || !up || !neighbor) throw new Error("Expected two chord stems and an ordinary stem.");
  expect(down.color).toBe(neighbor.color);
  expect(up.color).not.toBe(down.color);
  const staff = layout.geometry.notes.filter(({ view }) => view === "staff");
  const centerY = ({ y, height }: Box) => y + height / 2;
  const upper = staff.filter(({ event }) => event === "upper");
  const lower = staff.filter(({ event }) => event === "lower");
  expect(upper).toHaveLength(4);
  expect(lower).toHaveLength(3);
  expect(up.y).toBeLessThan(Math.min(...upper.map(({ box }) => centerY(box))) - 20 * scale);
  expect(down.y + down.height).toBeGreaterThan(Math.max(...lower.map(({ box }) => centerY(box))) + 20 * scale);

  for (const { note, event, box } of staff) {
    const { color, ...shape } = event === "upper" ? up : event === "lower" ? down : neighbor;
    const proof = await attachmentPixels({ name: note, box, color, shape }, scale);
    expect.soft(proof, `${note} should join its own ${event} stem`).toEqual({ painted: true, connected: true });
  }
  await page.evaluate(() => {
    for (const element of document.querySelectorAll<SVGElement>("svg, svg rect, svg g[class^='tl-head-'] text")) {
      element.style.visibility = "";
    }
  });
}

/** Test one physical head against its stem with decorations, lines and every other head hidden. */
async function attachmentPixels(stem: StemProof, scale: number) {
  const head = await page.evaluate(
    ({ stem, scale }) => {
      const stemX = stem.shape.x + stem.shape.width / 2;
      for (const svg of document.querySelectorAll<SVGSVGElement>("svg")) svg.style.visibility = "hidden";
      for (const rect of document.querySelectorAll<SVGRectElement>("svg rect")) {
        const box = rect.getBoundingClientRect();
        const onStem = box.x <= stemX && box.right >= stemX;
        const axial = Math.abs(box.width - stem.shape.width) < 0.05;
        const junction =
          Math.abs(box.height - stem.shape.width) < 0.05 &&
          box.height < 2 * scale &&
          box.x <= stem.shape.x + stem.shape.width + 0.05 &&
          box.right >= stem.shape.x - 0.05;
        rect.style.visibility =
          ((onStem && axial) || junction) && getComputedStyle(rect).fill === stem.color ? "visible" : "hidden";
      }
      let body: { x: number; y: number; width: number } | undefined;
      for (const group of document.querySelectorAll<SVGGElement>('g[class^="tl-head-"]')) {
        const text = group.querySelector<SVGTextElement>("text");
        if (!text) continue;
        const origin = new DOMPoint().matrixTransform(text.getScreenCTM() ?? undefined);
        const { x, y, width, height } = stem.box;
        const belongs = origin.x >= x - 0.1 && origin.x < x + width && Math.abs(origin.y - y - height / 2) < 0.05;
        text.style.visibility = belongs ? "visible" : "hidden";
        if (belongs) body = { x: origin.x, y: origin.y, width: text.getBoundingClientRect().width };
      }
      if (!body) throw new Error(`Missing primary notehead of ${stem.name}`);
      return body;
    },
    { stem, scale },
  );
  const png = (await page.screenshot()).toString("base64");
  return page.evaluate(
    async ({ png, stem, head, scale }) => {
      const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${png}`)).blob());
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height).getContext("2d");
      if (!canvas) throw new Error("Missing pixel canvas");
      canvas.drawImage(bitmap, 0, 0);
      bitmap.close();
      const ratio = devicePixelRatio;
      const padding = 2 * scale;
      const left = Math.floor((Math.min(stem.shape.x, head.x) - padding) * ratio);
      const top = Math.floor((Math.min(stem.shape.y, stem.box.y) - padding) * ratio);
      const right = Math.ceil((Math.max(stem.shape.x + stem.shape.width, head.x + head.width) + padding) * ratio);
      const bottom = Math.ceil(
        (Math.max(stem.shape.y + stem.shape.height, stem.box.y + stem.box.height) + padding) * ratio,
      );
      const width = right - left;
      const height = bottom - top;
      const { data } = canvas.getImageData(left, top, width, height);
      const inkAt = (x: number, y: number) => (data[(y * width + x) * 4] ?? 255) < 224;
      const from = Math.round((stem.shape.x + stem.shape.width / 2) * ratio) - left;
      const at = Math.round((stem.shape.y + stem.shape.height / 2) * ratio) - top;
      const seen = new Uint8Array(width * height);
      const queue = [at * width + from];
      if (inkAt(from, at)) seen[at * width + from] = 1;
      else queue.pop();
      for (let cursor = 0; cursor < queue.length; cursor++) {
        const pixel = queue[cursor];
        if (pixel === undefined) continue;
        const x = pixel % width;
        const y = Math.floor(pixel / width);
        for (const [px, py] of [
          [x - 1, y],
          [x + 1, y],
          [x, y - 1],
          [x, y + 1],
        ] as const) {
          const next = py * width + px;
          if (px < 0 || px >= width || py < 0 || py >= height || seen[next] || !inkAt(px, py)) continue;
          seen[next] = 1;
          queue.push(next);
        }
      }
      // The core of the painted body is broader than any stem or junction at this scale.
      let painted = 0;
      let connected = 0;
      for (let row = Math.ceil((head.y - 2 * scale) * ratio) - top; row < (head.y + 2 * scale) * ratio - top; row++) {
        for (let x = Math.ceil((head.x + 2 * scale) * ratio) - left; x < (head.x + 7 * scale) * ratio - left; x++) {
          if (inkAt(x, row)) painted++;
          if (seen[row * width + x]) connected++;
        }
      }
      const bodyPixels = 6 * (scale * ratio) ** 2;
      return { painted: painted > bodyPixels, connected: connected > bodyPixels };
    },
    { png, stem, head, scale },
  );
}

test.each([
  [320, 1],
  [760, 1.5],
])("keeps the Ghost brackets legible on a down stem at width %s and scale %s", async (width, scale) => {
  const quarter = value("quarter");
  const score = scoreWindow(GUITAR, [
    {
      name: "guitar",
      clef: "trebleOctaveDown",
      key: 1,
      bars: [
        [
          [notes("upper", "0", quarter, note("low", "G4", { string: 3, fret: 0 }))],
          [notes("down", "0", quarter, ghost, natural)],
        ],
      ],
    },
  ]);
  const layout = await page.evaluate(
    ({ score, width, scale }) => window.lab.show(score, width, scale, { staff: "guitar", voice: 2 }),
    { score, width, scale },
  );
  await page.setViewportSize({ width: Math.ceil(layout.width), height: Math.ceil(layout.height) });
  await capture(`down-${width}-${scale}`);
  const head = ghostHead(layout);
  const stems = await stemRects(scale);
  expect(stems).toHaveLength(2);
  const down = stems.find((stem) => stem.color === "rgb(0, 0, 0)");
  if (!down) throw new Error("Missing active down stem");
  expect(down.y + down.height).toBeGreaterThan(head.box.y + head.box.height + 20 * scale);
  await expectGhostBrackets(head, scale, down);
  const { color, ...shape } = down;
  await expect(attachmentPixels({ name: head.note, box: head.box, color, shape }, scale)).resolves.toEqual({
    painted: true,
    connected: true,
  });
});

test("a marked and a plain whole note keep separate heads without stems", async () => {
  const score = guitar([notes("whole", "0", value("whole"), ghost, note("sibling", "B5", { string: 1, fret: 7 }))]);
  const layout = await page.evaluate((score) => window.lab.show(score, 520, 1), score);
  expect(await stemRects(1)).toEqual([]);
  const mark = layout.geometry.notes.find(({ note, view }) => note === ghost.note && view === "staff");
  const sibling = layout.geometry.notes.find(({ note, view }) => note === "sibling" && view === "staff");
  if (!mark || !sibling) throw new Error("Expected both whole heads.");
  await expectGhostBrackets(mark, 1);
  expect(mark.box.x).not.toBe(sibling.box.x);
  for (const { note, box } of [mark, sibling]) {
    expect(noteAt(layout.geometry, box.x + box.width / 2, box.y + box.height / 2)).toMatchObject({
      note,
      event: "whole",
      view: "staff",
    });
  }
});

test("both Ghost brackets stay uncut when the native stem already touches the head", async () => {
  const quarter = value("quarter");
  const score = scoreWindow(GUITAR, [
    {
      name: "guitar",
      clef: "trebleOctaveDown",
      key: 1,
      bars: [
        [
          [notes("ghost", "0", quarter, ghost)],
          [notes("other", "0", quarter, note("low", "G4", { string: 3, fret: 0 }))],
        ],
      ],
    },
  ]);
  const layout = await page.evaluate((score) => window.lab.show(score, 520, 1, { staff: "guitar", voice: 1 }), score);
  const active = (await stemRects(1)).find(({ color }) => color === "rgb(0, 0, 0)");
  if (!active) throw new Error("Missing native Ghost stem.");
  const head = ghostHead(layout);
  await expectGhostBrackets(head, 1);
  const { color, ...shape } = active;
  await expect(attachmentPixels({ name: head.note, box: head.box, color, shape }, 1)).resolves.toEqual({
    painted: true,
    connected: true,
  });
});

test("refuses a contradictory harmonic in the actual stage", async () => {
  const score = guitar([notes("note", "0", value("quarter"), { ...natural, harmonic: { key: 83, touch: 19 } })]);
  await expect(page.evaluate((score) => window.lab.show(score, 550, 1), score)).rejects.toThrow();
});
