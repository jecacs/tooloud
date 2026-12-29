import { fileURLToPath } from "node:url";
import { type Browser, chromium, type Page } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import { afterAll, beforeAll, expect, test } from "vitest";
import {
  type Layout,
  type NoteView,
  noteAt,
  type ScoreWindow,
  type TransitionKind,
  validScoreBends,
  validScoreTransitions,
} from "../src/index.ts";
import { bendScore, earlyPeak, first, latePeak, sibling } from "./bend-score.ts";
import type {} from "./chrome/page.ts";
import { linesOf, middleOf, signsOf } from "./drawing.ts";
import { guitar, notes, pitch, space, value } from "./scores.ts";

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
  page = await browser.newPage({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
  await page.goto(server.resolvedUrls?.local[0] ?? "");
  await page.waitForFunction(() => window.lab);
});
afterAll(async () => {
  await browser?.close();
  await server?.close();
});

const views = ["staff", "tab"] as const;
const show = (score: ScoreWindow, width: number, scale: number) =>
  page.evaluate(([score, width, scale]) => window.lab.show(score, width, scale, { staff: "guitar", voice: 1 }), [
    score,
    width,
    scale,
  ] as const);

async function marks() {
  return page.locator("g[data-bend]").evaluateAll((groups) =>
    groups.map((group) => {
      const path = group.querySelector<SVGPathElement>("path[data-bend-curve]");
      const label = group.querySelector("text");
      if (!path || !label) throw new Error("Missing contour or amount.");
      const points = [...(path.getAttribute("d") ?? "").matchAll(/[ML](-?[\d.]+) (-?[\d.]+)/g)].map(([, x, y]) => ({
        x: Number(x),
        y: Number(y),
      }));
      const box = group.getBoundingClientRect();
      const svgTop = group.closest("svg")?.getBoundingClientRect().top;
      return {
        note: group.getAttribute("data-bend"),
        view: group.getAttribute("data-view"),
        points,
        ink: { left: box.left, right: box.right, top: box.top, bottom: box.bottom },
        svgTop,
        text: label.textContent,
        labelWidth: label.getBBox().width,
        color: path.getAttribute("stroke"),
        pointerEvents: getComputedStyle(path).pointerEvents,
      };
    }),
  );
}

function expectLinked(layout: Layout, names: readonly string[]) {
  for (const note of names) {
    for (const view of views) {
      const { x, y } = middleOf(layout, note, view);
      expect(noteAt(layout.geometry, x, y)).toMatchObject({ note, view });
    }
  }
}

test("paints authored timing, exact peak and release on the linked chord and both voices through reflow", async () => {
  const wide = await show(bendScore(earlyPeak), 1160, 1);
  const initial = await marks();
  expect(initial).toHaveLength(6);
  expectLinked(wide, ["first", "sibling", "next", "lowerVoice", "edge"]);
  const mutated = await show(bendScore(latePeak), 1160, 1);
  expect(mutated.geometry).toEqual(wide.geometry);
  const moved = await marks();
  const groupOf = (rendered: typeof moved, note: string, view: string) => {
    const mark = rendered.find((candidate) => candidate.note === note && candidate.view === view);
    if (!mark) throw new Error(`Missing ${view} bend for ${note}.`);
    return mark;
  };
  for (const view of views) {
    const before = groupOf(initial, "first", view);
    const after = groupOf(moved, "first", view);
    const release = groupOf(initial, "lowerVoice", view);
    const [start, peak, middle, end] = before.points;
    if (!start || !peak || !middle || !end) throw new Error("The authored contour lost a point.");
    expect(peak.x - start.x).toBeCloseTo((end.x - start.x) * 0.25);
    expect(middle.x - start.x).toBeCloseTo((end.x - start.x) * 0.75);
    expect(peak.y).toBeLessThan(middle.y);
    expect(middle.y).toBeLessThan(start.y);
    expect(end.y).toBe(start.y);
    expect(after.points[0]).toEqual(start);
    expect(after.points[1]?.y).toBe(peak.y);
    expect(after.points[1]?.x ?? 0).toBeGreaterThan(peak.x);
    expect(after.points[3]).toEqual(end);
    expect(before.text).toBe(view === "staff" ? "①200¢" : "200¢");
    expect(release.text).toBe(view === "staff" ? "③200¢" : "200¢");
    expect(release.points[0]?.y ?? Infinity).toBeLessThan(release.points[3]?.y ?? 0);
    expect(before.color).toBe("#000");
    expect(release.color).not.toBe(before.color);
    expect(before.ink.right).toBeLessThan(release.ink.left);
    const siblingBox = wide.geometry.notes.find(({ note, view: own }) => note === "sibling" && view === own)?.box;
    if (!siblingBox) throw new Error("Missing sibling geometry.");
    expect(before.ink.left).toBeGreaterThan(siblingBox.x + siblingBox.width);
    expect(before.ink.right).toBeLessThan(linesOf(wide, "m16", view).right);
    expect(
      noteAt(wide.geometry, (before.ink.left + before.ink.right) / 2, (before.ink.top + before.ink.bottom) / 2),
    ).toBeNull();
  }

  // Verify raster output with the curve present and then hidden on the same drawing.
  for (const view of views) {
    const locator = page.locator(`g[data-bend="first"][data-view="${view}"]`);
    const box = await locator.boundingBox();
    if (!box) throw new Error("Missing painted bend bounds.");
    const clip = {
      x: Math.floor(box.x) - 1,
      y: Math.floor(box.y) - 1,
      width: Math.ceil(box.width) + 4,
      height: Math.ceil(box.height) + 4,
    };
    const visible = await page.screenshot({ clip });
    await locator.evaluate((element) => element.setAttribute("visibility", "hidden"));
    const hidden = await page.screenshot({ clip });
    expect(visible.equals(hidden)).toBe(false);
    await locator.evaluate((element) => element.removeAttribute("visibility"));
  }

  await page.setViewportSize({ width: 980, height: 720 });
  const compact = await show(bendScore(earlyPeak), 420, 1.5);
  expectLinked(compact, ["first", "sibling", "next", "lowerVoice", "edge"]);
  const zoomed = await marks();
  expect(zoomed).toHaveLength(6);
  for (const view of views) {
    const original = groupOf(initial, "first", view);
    const firstMark = groupOf(zoomed, "first", view);
    const lastMark = groupOf(zoomed, "edge", view);
    expect(firstMark.svgTop).toBeLessThan(lastMark.svgTop ?? 0);
    expect(Math.abs(firstMark.labelWidth - original.labelWidth * 1.5)).toBeLessThan(0.25);
    expect(lastMark.ink.right).toBeLessThan(linesOf(compact, "m17", view).right);
    expect(firstMark.pointerEvents).toBe("none");
    expect(lastMark.pointerEvents).toBe("none");
  }
  await show(bendScore(earlyPeak, false), 420, 1.5);
  expect((await marks()).map(({ note }) => note)).toEqual(["edge", "edge"]);
  const cleared = await show(bendScore(undefined, false), 420, 1.5);
  expect(await marks()).toHaveLength(0);
  expectLinked(cleared, ["edge"]);
});

test("engraves crowded and final bent attacks without clipping marks or touching ordinary sibling articulations", async () => {
  const length = value("sixteenth");
  const cells = Array.from({ length: 16 }, (_, index) =>
    notes(
      `e${index}`,
      `${index}/4`,
      length,
      { ...first, note: `n${index}`, bend: earlyPeak },
      { ...sibling, note: `s${index}`, articulation: "staccato" },
    ),
  );
  const layout = await show(guitar(cells), 250, 1);
  const rendered = await marks();
  expect(rendered).toHaveLength(32);
  expect(signsOf(layout).filter(({ code }) => code === 0xe4a2 || code === 0xe4a3)).toHaveLength(16);
  expectLinked(layout, ["n0", "s0", "n14", "s14", "n15", "s15"]);
  for (const view of views) {
    const line = linesOf(layout, "m1", view);
    const sequence = rendered.filter((mark) => mark.view === view);
    for (const [index, mark] of sequence.entries()) {
      const following = layout.geometry.notes.find(({ note, view: own }) => note === `n${index + 1}` && own === view);
      expect(mark.note).toBe(`n${index}`);
      expect(mark.points).toHaveLength(4);
      expect(mark.labelWidth).toBeGreaterThan(20);
      expect(mark.ink.right).toBeLessThan(following?.box.x ?? line.right);
      expect(mark.ink.top).toBeGreaterThanOrEqual(mark.svgTop ?? 0);
      expect(mark.pointerEvents).toBe("none");
    }
  }
});

const quarter = value("quarter");
const f = { ...sibling, stop: { string: 2, fret: 6 }, written: pitch("F5"), sounding: pitch("F4"), midi: 65 };
const a = { ...sibling, stop: { string: 2, fret: 10 }, written: pitch("A5"), sounding: pitch("A4"), midi: 69 };

function connectedChord(kind: TransitionKind | "tie", split: boolean, linked = true) {
  const [start, end] = kind === "pullOff" ? [a, f] : [f, kind === "tie" ? f : a];
  const source: NoteView =
    kind === "tie" ? { ...start, tieTo: "dest" } : { ...start, transitionTo: { note: "dest", kind } };
  const dest: NoteView =
    kind === "tie"
      ? { ...end, note: "dest", tieFrom: source.note }
      : { ...end, note: "dest", transitionFrom: { note: source.note, kind } };
  const chord = notes("a", split ? "3" : "0", quarter, { ...first, bend: earlyPeak }, linked ? source : start);
  const arrival = notes("b", split ? "0" : "1", quarter, linked ? dest : { ...end, note: "dest" });
  if (!split) return guitar([chord, arrival]);
  const score = guitar([space("0", value("half", 1)), chord], [arrival, space("1", value("half", 1))]);
  return {
    ...score,
    measures: score.measures.map((bar) => (bar.number === 1 ? { ...bar, actualLength: "4" } : bar)),
  };
}

function linkAtBend(note: string, view: string, link: string) {
  return page.locator(`g[data-bend="${note}"][data-view="${view}"]`).evaluate((group, selector) => {
    if (!(group instanceof SVGGElement)) throw new Error("Missing bend group.");
    const box = group.getBBox();
    const links = [...(group.ownerSVGElement?.querySelectorAll<SVGPathElement>(selector) ?? [])];
    const intersects = links.some((path) => {
      const length = path.getTotalLength();
      for (let distance = 0; distance <= length; distance += 0.5) {
        const point = path.getPointAtLength(distance);
        if (
          point.x > box.x - 1 &&
          point.x < box.x + box.width + 1 &&
          point.y > box.y - 1 &&
          point.y < box.y + box.height + 1
        )
          return true;
      }
      return false;
    });
    return { intersects, links: links.length, label: group.textContent };
  }, link);
}

test.each([
  ["hammerOn", 420, 1, false],
  ["pullOff", 420, 1, false],
  ["shiftSlide", 420, 1, false],
  ["legatoSlide", 420, 1, false],
  ["tie", 420, 1, false],
  ["hammerOn", 210, 1.5, true],
  ["tie", 210, 1.5, true],
] as const)(
  "separates the bend from a sibling %s at %s px and scale %s (wrap: %s)",
  async (kind, width, scale, split) => {
    const score = connectedChord(kind, split);
    expect(validScoreBends(score)).toBe(true);
    expect(validScoreTransitions(score)).toBe(true);
    await show(connectedChord(kind, split, false), width, scale);
    const unlinked = await marks();
    const layout = await show(score, width, scale);
    const linked = await marks();
    expectLinked(layout, ["first", "sibling", "dest"]);
    for (const view of views) {
      const link = kind === "tie" ? `[data-tie="${view}"]` : `g[data-transition="${kind}"][data-view="${view}"] path`;
      expect(await page.locator(link).count()).toBe(split ? 2 : 1);
      const from = unlinked.find((mark) => mark.view === view)?.points[0];
      const to = linked.find((mark) => mark.view === view)?.points[0];
      if (!from || !to) throw new Error("Missing bend contour.");
      const label = view === "staff" || Math.abs(from.y - to.y) > 0.01 ? "①200¢" : "200¢";
      expect(await linkAtBend("first", view, link)).toEqual({ intersects: false, links: 1, label });
    }
  },
);

test("keeps a flat bend segment and amount clear of the painted double augmentation dots", async () => {
  const score = guitar([
    notes(
      "a",
      "0",
      value("quarter", 2),
      {
        ...first,
        bend: [
          [0, 0],
          [50, 0],
          [100, 4],
        ],
      },
      f,
    ),
  ]);
  const layout = await show(score, 420, 1);
  expectLinked(layout, ["first", "sibling"]);
  const [staff] = (await marks()).filter(({ view }) => view === "staff");
  if (!staff) throw new Error("Missing staff bend.");
  const dots = await page
    .locator("svg text")
    .evaluateAll((texts) =>
      texts.filter((text) => text.textContent === "\uE1E7").map((text) => text.getBoundingClientRect().right),
    );
  expect(dots.length).toBeGreaterThanOrEqual(2);
  expect(staff.ink.left).toBeGreaterThan(Math.max(...dots));
});

test("names the bent TAB string when a sibling tie moves its diagram away from that string", async () => {
  const bent: NoteView = {
    ...first,
    note: "bend5",
    stop: { string: 5, fret: 3 },
    written: pitch("C4"),
    sounding: pitch("C3"),
    midi: 48,
    bend: earlyPeak,
  };
  const tied = {
    ...first,
    note: "tie4",
    stop: { string: 4, fret: 6 },
    written: pitch("G#4"),
    sounding: pitch("G#3"),
    midi: 56,
  };
  const plain = {
    ...first,
    note: "plain6",
    stop: { string: 6, fret: 3 },
    written: pitch("G3"),
    sounding: pitch("G2"),
    midi: 43,
  };
  const dest = { ...tied, note: "dest" };
  await show(guitar([notes("a", "0", quarter, bent, tied, plain), notes("b", "1", quarter, dest)]), 420, 1);
  const control = (await marks()).find(({ view }) => view === "tab");
  expect(control?.text).toBe("200¢");

  const layout = await show(
    guitar([
      notes("a", "0", quarter, bent, { ...tied, tieTo: dest.note }, plain),
      notes("b", "1", quarter, { ...dest, tieFrom: tied.note }),
    ]),
    420,
    1,
  );
  expectLinked(layout, [bent.note, tied.note, plain.note, dest.note]);
  const moved = await marks();
  expect(moved).toHaveLength(2);
  const tab = moved.find(({ view }) => view === "tab");
  const staff = moved.find(({ view }) => view === "staff");
  expect(Math.abs((tab?.points[0]?.y ?? 0) - (control?.points[0]?.y ?? 0))).toBeGreaterThan(5);
  expect(await page.locator("[data-tie]").count()).toBe(2);
  for (const mark of [staff, tab]) {
    if (!mark || (mark.view !== "staff" && mark.view !== "tab")) throw new Error("Missing linked bend.");
    expect(mark.note).toBe(bent.note);
    expect(mark.text).toBe("⑤200¢");
    expect(mark.labelWidth).toBeGreaterThan(28);
    expect(mark.ink.right).toBeLessThan(linesOf(layout, "m1", mark.view).right);
    expect(await linkAtBend(bent.note, mark.view, `[data-tie="${mark.view}"]`)).toEqual({
      intersects: false,
      links: 1,
      label: "⑤200¢",
    });
  }
});
