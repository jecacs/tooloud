import { expect, test } from "vitest";
import { createAlphaTabRenderer, type Layout, noteAt, type ScoreWindow } from "../src/index.ts";
import { creditsOf, linesOf, middleOf, textsOf } from "./drawing.ts";
import { blank, GUITAR, guitar, note, notes, scoreWindow, value } from "./scores.ts";

function mark(score: ScoreWindow, labels: readonly (string | undefined)[]): ScoreWindow {
  return {
    ...score,
    measures: score.measures.map((head, index) => {
      const section = labels[index];
      return section === undefined ? head : { ...head, section };
    }),
  };
}

function sectionInk(layout: Layout) {
  const groups = /<g class="tl-section-([^"]*)">([\s\S]*?)<\/g>/g;
  const textElement = /^<text x="(\S+)" y="(\S+)"[^>]*>([^<]+)<\/text>$/;
  return layout.pieces.flatMap(({ box, svg }) =>
    [...svg.matchAll(groups)].map(([, index, content = ""]) => {
      expect(index).toMatch(/^(0|[1-9]\d*)$/);
      const ink = textElement.exec(content);
      if (!ink) throw new Error("A section group must contain exactly one nonempty text element.");
      const [, x, y, text = ""] = ink;
      return { index: Number(index), text, x: box.x + Number(x), y: box.y + Number(y) };
    }),
  );
}

function expectAboveBar(layout: Layout, { x, y }: { x: number; y: number }, measure: string) {
  const { left, right, top } = linesOf(layout, measure, "staff");
  expect(x).toBeGreaterThanOrEqual(left);
  expect(x).toBeLessThan(right);
  expect(y).toBeLessThan(top);
}

test("binds two identical printed labels to their own measures", async () => {
  const page = guitar(
    [notes("first attack", "0", value("whole"), note("first note", "E5", { string: 1, fret: 0 }))],
    blank(),
    [notes("last attack", "0", value("whole"), note("last note", "G5", { string: 1, fret: 3 }))],
  );
  const score = mark(page, ["Verse", undefined, "Verse"]);
  const renderer = createAlphaTabRenderer();
  try {
    const layout = await renderer.layout({ score, width: 980, scale: 1 });
    expect(textsOf(layout).filter(({ text }) => text === "Verse")).toHaveLength(2);
    for (const [name, event] of [
      ["first note", "first attack"],
      ["last note", "last attack"],
    ] as const) {
      for (const view of ["staff", "tab"] as const) {
        const { x, y } = middleOf(layout, name, view);
        expect(noteAt(layout.geometry, x, y)).toMatchObject({ note: name, event, view });
      }
    }

    const ink = sectionInk(layout);
    expect(ink.map(({ index, text }) => ({ index, text }))).toEqual([
      { index: 0, text: "Verse" },
      { index: 2, text: "Verse" },
    ]);
    for (const label of ink) expectAboveBar(layout, label, label.index === 0 ? "m1" : "m3");
  } finally {
    renderer.dispose();
  }
});

test("draws a rehearsal mark above the start of an empty measure", async () => {
  const score = mark(
    guitar([notes("attack", "0", value("whole"), note("open", "E5", { string: 1, fret: 0 }))], blank()),
    [undefined, "Verse"],
  );
  const renderer = createAlphaTabRenderer();
  try {
    const layout = await renderer.layout({ score, width: 980, scale: 1 });
    expect(textsOf(layout).map(({ text }) => text)).toEqual(expect.arrayContaining(["1", "0"]));
    for (const view of ["staff", "tab"] as const) {
      const { x, y } = middleOf(layout, "open", view);
      expect(noteAt(layout.geometry, x, y)).toMatchObject({ note: "open", event: "attack", view });
    }

    const [label, ...others] = textsOf(layout).filter(({ text }) => text === "Verse");
    if (!label) throw new Error("Missing Verse on the page.");
    expect(others).toEqual([]);
    expectAboveBar(layout, label, "m2");
  } finally {
    renderer.dispose();
  }
});

test.each([1, 1.25, 2])("prints literal sections alongside shared TAB labels at scale %s", async (scale) => {
  const opening = [
    notes(
      "shared string",
      "0",
      value("whole"),
      { ...note("dead", "E5", { string: 1, fret: 0 }), articulation: "dead" },
      note("octave", "E6", { string: 1, fret: 12 }),
    ),
  ];
  const score = mark(guitar(opening, blank(), blank(), blank(), blank()), [
    "x",
    "tl-section-0",
    "-1",
    `<tag>&"'`,
    "12",
  ]);
  const renderer = createAlphaTabRenderer();
  try {
    const marked = await renderer.layout({ score, width: 900, scale });
    const texts = textsOf(marked);
    const ink = sectionInk(marked);
    expect(ink.map(({ index, text }) => [index, text])).toEqual([
      [0, "x"],
      [1, "tl-section…"],
      [2, "-1"],
      [3, "&lt;tag&gt;&amp;&quot;&#39;"],
      [4, "12"],
    ]);
    for (const label of ink) expectAboveBar(marked, label, `m${label.index + 1}`);
    expect(marked.pieces.some(({ svg }) => svg.includes("<tag>"))).toBe(false);
    expect(texts.filter(({ text }) => text.startsWith("tl-section")).map(({ text }) => text)).toEqual(["tl-section…"]);
    expect(texts.filter(({ text }) => text === "12")).toHaveLength(2);
    const xs = texts.filter(({ text }) => text === "x");
    expect(xs).toHaveLength(2);
    expect(xs[0]?.y).toBeLessThan(linesOf(marked, "m1", "staff").top);
    expect(xs[1]?.y).toBeGreaterThan(linesOf(marked, "m1", "tab").top - 13 * scale);
    for (const name of ["dead", "octave"]) {
      for (const view of ["staff", "tab"] as const) {
        const { x, y } = middleOf(marked, name, view);
        expect(noteAt(marked.geometry, x, y)).toMatchObject({ note: name, event: "shared string", view });
      }
    }
  } finally {
    renderer.dispose();
  }
});

test.each([1, 1.25, 2])("bounds adjacent long marks on a later window at scale %s", async (scale) => {
  const page = scoreWindow(GUITAR, [{ name: "guitar", clef: "trebleOctaveDown", key: 0, bars: [[], [blank()], []] }], {
    first: 254,
    measureCount: 256,
  });
  const labels = [`${"A".repeat(31)}B`, `${"A".repeat(31)}C`, "界".repeat(32)];
  const score = mark(page, labels);
  const renderer = createAlphaTabRenderer();
  try {
    const width = 522;
    const marked = await renderer.layout({ score, width, scale });
    expect(marked.width).toBeLessThanOrEqual(width + 0.1);
    expect(creditsOf(marked)).toHaveLength(1);
    const ink = sectionInk(marked);
    expect(ink.map(({ index }) => index)).toEqual([0, 1, 2]);
    expect(ink[0]?.text).toBe(ink[1]?.text);
    expect(textsOf(marked).filter(({ text }) => /^[A界]/.test(text))).toEqual(
      ink.map(({ x, y, text }) => ({ x, y, text })),
    );
    for (const label of ink) {
      expect(label.text).toMatch(label.index === 2 ? /^界+…$/ : /^A+…$/);
      expect(label.text.length).toBeLessThan(32);
      expectAboveBar(marked, label, `m${254 + label.index}`);
    }
    expect(score.measures.map(({ section }) => section)).toEqual(labels);
  } finally {
    renderer.dispose();
  }
});

test.each([1, 1.25, 2])("groups only visible sections across a two-guitar page at scale %s", async (scale) => {
  const staff = guitar(
    [notes("attack", "0", value("whole"), note("open", "E5", { string: 1, fret: 0 }))],
    blank(),
    blank(),
    blank(),
    blank(),
    blank(),
  );
  const other = scoreWindow(GUITAR, [
    {
      name: "other guitar",
      clef: "trebleOctaveDown",
      key: 1,
      bars: Array.from({ length: 6 }, () => [blank()]),
    },
  ]);
  const page = { ...staff, parts: [...staff.parts, ...other.parts.map((part) => ({ ...part, part: "p2" }))] };
  const score = mark(page, ["Verse", undefined, undefined, undefined, undefined, "Outro"]);
  const renderer = createAlphaTabRenderer();
  try {
    const width = Math.round(240 * scale) + 12;
    const visible = await renderer.layout({ score, width, scale });
    expect(linesOf(visible, "m6", "staff").top).toBeGreaterThan(linesOf(visible, "m1", "staff").top);
    expect(linesOf(visible, "m1", "staff", "other guitar").top).toBeGreaterThan(linesOf(visible, "m1", "staff").top);
    const ink = sectionInk(visible);
    expect(ink.map(({ index, text }) => [index, text])).toEqual([
      [0, "Verse"],
      [5, "Outro"],
    ]);
    for (const label of ink) expectAboveBar(visible, label, label.index === 0 ? "m1" : "m6");
    expect(textsOf(visible).filter(({ text }) => text === "Verse" || text === "Outro")).toHaveLength(2);

    // At this width there is no room even for an ellipsis.
    const omitted = await renderer.layout({ score, width: Math.round(60 * scale) + 12, scale });
    expect(sectionInk(omitted)).toEqual([]);
    expect(textsOf(omitted).some(({ text }) => /^(?:V|O|…|tl-section-)/.test(text))).toBe(false);

    const unmarked = await renderer.layout({ score: page, width, scale });
    expect(sectionInk(unmarked)).toEqual([]);
    expect(textsOf(unmarked).some(({ text }) => /^(?:V|O|…|tl-section-)/.test(text))).toBe(false);
    for (const layout of [visible, omitted, unmarked]) {
      for (const view of ["staff", "tab"] as const) {
        const { x, y } = middleOf(layout, "open", view);
        expect(noteAt(layout.geometry, x, y)).toMatchObject({ note: "open", event: "attack", view });
      }
    }
  } finally {
    renderer.dispose();
  }
});
