import {
  type Cell,
  type CellBox,
  createAlphaTabRenderer,
  type LinesBox,
  type NoteView,
  type Shown,
} from "@too-loud/notation-adapter";
import { expect, test, vi } from "vitest";
import { Editor } from "../src/editor/editor.ts";
import { paintedAnchors, playheadX, playingMeasure } from "../src/editor/Playhead.tsx";
import type { Preview, PreviewCall } from "../src/playback/player.ts";
import { transportFor } from "../src/playback/transport.ts";
import { startRust } from "./rust.ts";

/** Schedules silently and advances only when a test supplies an output frame. */
class SilentOutput {
  readonly destination = {};
  readonly attacks: number[] = [];
  currentTime = 0;
  state = "suspended";
  onstatechange: (() => void) | null = null;

  constructor(readonly sampleRate: number) {}

  async resume() {
    this.state = "running";
  }

  async close() {
    this.state = "closed";
  }

  createChannelMerger() {
    return { connect() {}, disconnect() {} };
  }

  createGain() {
    return {
      connect() {},
      disconnect() {},
      gain: {
        value: 0,
        cancelScheduledValues() {},
        setValueAtTime() {},
        linearRampToValueAtTime() {},
        exponentialRampToValueAtTime() {},
      },
    };
  }

  createOscillator() {
    return {
      frequency: { value: 0 },
      connect() {},
      disconnect() {},
      start: (time: number) => this.attacks.push(Math.round(time * this.sampleRate)),
      stop() {},
    };
  }
}

function performance(rate: number) {
  const frame = (at48k: number) => Math.round((at48k * rate) / 48_000);
  const bars = [
    { number: 2, start: 0, end: frame(168_000) },
    { number: 3, start: frame(168_000), end: frame(264_000) },
    { number: 2, start: frame(264_000), end: frame(360_000) },
  ] as const;
  return {
    session: "session",
    revision: "0",
    rate,
    endFrame: frame(360_000),
    bars,
    // These are two attacks on the sounding part; the active part can be blank.
    holds: [
      { part: "guitar", key: 64, velocity: 80, start: 0, end: frame(96_000) },
      { part: "guitar", key: 67, velocity: 80, start: 0, end: frame(96_000) },
    ],
    cursor: [
      [
        ["0", 0, 0],
        ["1", frame(24_000), 0.25],
        ["2", frame(72_000), 0.5],
        ["4", frame(168_000), 1],
      ],
      [
        ["0", frame(168_000), 0],
        ["4", frame(264_000), 1],
      ],
      [
        ["0", frame(264_000), 0],
        ["2", frame(312_000), 0.5],
        ["4", frame(360_000), 1],
      ],
    ],
  } as const satisfies Preview;
}

function withTransport(
  preview: Preview,
  loop: false | { throughBar: number },
  run: (
    at: (outputFrame: number) => ReturnType<ReturnType<typeof transportFor>["update"]>,
    attacks: readonly number[],
  ) => void,
) {
  const output = new SilentOutput(preview.rate);
  const transport = transportFor(output as unknown as BaseAudioContext, preview, 2, loop);
  try {
    run((outputFrame) => {
      output.currentTime = outputFrame / preview.rate;
      return transport.update();
    }, output.attacks);
  } finally {
    transport.dispose();
  }
}

const value = { base: "half", dots: 0, tuplet: null } as const;
const open = { step: "E", alteration: 0, octave: 4 } as const;
const chord: readonly NoteView[] = [1, 2].map((string) => ({
  note: `tone-${string}`,
  written: { ...open, octave: 5 },
  sounding: open,
  midi: 64,
  stop: { string, fret: string === 1 ? 0 : 5 },
  diagnostics: [],
  percussion: null,
}));

function shown(tabSpan?: Pick<LinesBox, "left" | "right">): Shown {
  const measure = "written-bar-two";
  const parts = ["guitar", "blank"].map((staff) => {
    const cells: readonly Cell[] =
      staff === "guitar"
        ? [
            { kind: "space", onset: "0", value },
            { kind: "notes", event: "chord", onset: "2", value, notes: chord },
          ]
        : [{ kind: "space", onset: "0", value: { ...value, base: "whole" } }];
    return {
      part: staff,
      instrument: {
        kind: "fretted" as const,
        strings: [{ string: 1, open, midi: 64 }],
        capo: 0,
        highestFret: 22,
      },
      staves: [
        {
          staff,
          bars: [
            {
              measure,
              clef: "trebleOctaveDown" as const,
              writtenKey: 0,
              ladder: [],
              voices: [
                { voice: 1, cells },
                {
                  voice: 2,
                  cells: [{ kind: "space" as const, onset: "0", value: { ...value, base: "whole" as const } }],
                },
              ],
            },
          ],
        },
      ],
    };
  });
  const cells: readonly CellBox[] = [
    { staff: "guitar", voice: 1, measure, index: 0, onset: "0", event: null, x: 40, end: 130 },
    { staff: "guitar", voice: 1, measure, index: 1, onset: "2", event: "chord", x: 130, end: 200 },
    { staff: "guitar", voice: 2, measure, index: 0, onset: "0", event: null, x: 54, end: 200 },
    { staff: "blank", voice: 1, measure, index: 0, onset: "0", event: null, x: 60, end: 260 },
  ];
  const staffLine: LinesBox = {
    staff: "guitar",
    measure,
    left: 10,
    right: 200,
    top: 20,
    count: 5,
    gap: 5,
    view: "staff",
  };
  const tabLine = { ...staffLine, top: 70, count: 6, view: "tab" } as const;
  return {
    generation: 1,
    score: {
      session: "session",
      revision: "0",
      measureCount: 3,
      measures: [{ measure, number: 2, meter: null }],
      parts,
    },
    layout: {
      width: 400,
      height: 300,
      pieces: [],
      geometry: {
        cells,
        lines: [
          staffLine,
          { ...tabLine, ...tabSpan },
          { ...staffLine, staff: "blank", right: 260, top: 110 },
          { ...tabLine, staff: "blank", right: 260, top: 160 },
        ],
        notes: chord.flatMap(({ note }, index) => [
          { note, event: "chord", view: "staff" as const, box: { x: 125 + 8 * index, y: 25, width: 5, height: 5 } },
          { note, event: "chord", view: "tab" as const, box: { x: 127, y: 74 + 5 * index, width: 6, height: 5 } },
        ]),
      },
    },
  };
}

function xFrom(
  drawing: Shown,
  position: ReturnType<ReturnType<typeof transportFor>["update"]>,
  staff = "guitar",
  voice = 1,
): number | undefined {
  if (!position?.cursor) return undefined;
  const bar = playingMeasure(drawing, position.bar, staff, voice);
  if (!bar) return undefined;
  return playheadX(paintedAnchors(bar.cells, position.cursor.anchors), position.cursor.frame);
}

test.each([48_000, 44_100])("the same printed chord column is reached in both passes at %i Hz", (rate) => {
  const preview = performance(rate);
  const lead = Math.ceil(0.03 * rate);
  const drawing = shown();
  withTransport(preview, false, (at, attacks) => {
    at(0);
    const first = at(lead + preview.cursor[0][2][1]);
    const second = at(lead + preview.cursor[2][1][1]);
    expect(first?.progress).toBe(3 / 7);
    expect(second?.progress).toBe(1 / 2);
    expect(first).toMatchObject({
      bar: 2,
      cursor: {
        occurrence: 0,
        frame: rate * 1.5,
        anchors: preview.cursor[0],
        timing: { rate, endFrame: rate * 7.5 },
      },
    });
    expect(second).toMatchObject({
      bar: 2,
      cursor: {
        occurrence: 2,
        frame: rate * 6.5,
        anchors: preview.cursor[2],
        timing: { rate, endFrame: rate * 7.5 },
      },
    });
    expect(xFrom(drawing, first)).toBe(130);
    expect(xFrom(drawing, second)).toBe(130);
    expect(xFrom(drawing, first, "blank")).toBe(160);
    expect(xFrom(drawing, second, "blank")).toBe(160);
    expect(attacks).toEqual([lead, lead]);
  });
});

test.each([48_000, 44_100])("uses a tempo cut within a printed cell at %i Hz", (rate) => {
  const preview = performance(rate);
  const drawing = shown();
  const lead = Math.ceil(0.03 * rate);
  const cut = preview.cursor[0][1][1];
  withTransport(preview, false, (at) => {
    expect(at(0)).toEqual({ bar: 2, progress: 0 });
    expect(at(lead - 1)).toEqual({ bar: 2, progress: 0 });
    const opening = at(lead);
    expect(opening).toMatchObject({
      bar: 2,
      cursor: { occurrence: 0, frame: 0, timing: { rate, endFrame: rate * 7.5 } },
    });
    expect(xFrom(drawing, opening)).toBe(40);
    expect(xFrom(drawing, at(lead + cut / 2))).toBe(62.5);
    expect(xFrom(drawing, at(lead + cut))).toBe(85);
    expect(xFrom(drawing, at(lead + cut * 2))).toBe(107.5);
    expect(xFrom(drawing, at(lead + cut * 2), "blank")).toBe(135);
    expect(xFrom(drawing, at(lead + cut * 2), "guitar", 2)).toBe(108.75);
    expect(xFrom(drawing, at(lead + preview.bars[0].end - 1))).toBeLessThan(200);
    expect(at(lead + preview.bars[0].end)).toMatchObject({
      bar: 3,
      progress: 0,
      cursor: { occurrence: 1, frame: preview.bars[1].start },
    });
    expect(xFrom(drawing, at(lead + preview.bars[0].end))).toBeUndefined();
    expect(at(lead + preview.endFrame)).toBeUndefined();
  });
});

test.each([48_000, 44_100])("keeps the selected occurrence through two wraps at %i Hz", (rate) => {
  const preview = performance(rate);
  const drawing = shown();
  const lead = Math.ceil(0.03 * rate);
  const length = preview.bars[1].end;
  withTransport(preview, { throughBar: 3 }, (at, attacks) => {
    at(0);
    for (const start of [lead, lead + length, lead + 2 * length]) {
      expect(at(start)).toMatchObject({ bar: 2, progress: 0, cursor: { occurrence: 0, frame: 0 } });
      expect(xFrom(drawing, at(start + preview.cursor[0][2][1]))).toBe(130);
      expect(at(start + preview.bars[0].end)).toMatchObject({ bar: 3, progress: 0, cursor: { occurrence: 1 } });
      at(start + length - 1);
    }
    expect(attacks).toEqual(
      Array.from({ length: 4 }, (_, pass) => [lead + pass * length, lead + pass * length]).flat(),
    );
  });
});

const first = performance(48_000).cursor[0];

test.each([48_000, 44_100])("keeps audio and bar progress if display data fails at %i Hz", (rate) => {
  const base = performance(rate);
  const [opening] = base.cursor;
  const withFirst = (anchors: unknown) => [anchors, ...base.cursor.slice(1)];
  const invalid = [
    { name: "absent", cursor: undefined },
    { name: "null", cursor: null },
    { name: "short outer array", cursor: [opening] },
    { name: "bad start", cursor: withFirst([["0", 1, 0], ...opening.slice(1)]) },
    { name: "bad end", cursor: withFirst([...opening.slice(0, -1), ["4", base.bars[0].end - 1, 1]]) },
    { name: "collapsed frames", cursor: withFirst([opening[0], ["1", 0, 0.25], ...opening.slice(2)]) },
    { name: "collapsed fractions", cursor: withFirst([opening[0], ["1", opening[1][1], 0.5], ...opening.slice(2)]) },
    { name: "non-finite fraction", cursor: withFirst([opening[0], ["1", opening[1][1], NaN], ...opening.slice(2)]) },
    {
      name: "unsafe frame",
      cursor: withFirst([opening[0], ["1", Number.MAX_SAFE_INTEGER + 1, 0.25], ...opening.slice(2)]),
    },
    { name: "duplicate onset", cursor: withFirst([opening[0], ["0", opening[1][1], 0.25], ...opening.slice(2)]) },
    {
      name: "unbounded onset",
      cursor: withFirst([opening[0], ["1".repeat(42), opening[1][1], 0.25], ...opening.slice(2)]),
    },
  ];
  const lead = Math.ceil(0.03 * rate);
  for (const { name, cursor } of invalid) {
    const preview = { ...base, cursor } as Preview;
    withTransport(preview, false, (at, attacks) => {
      expect(at(0), name).toEqual({ bar: 2, progress: 0 });
      expect(at(lead + opening[2][1]), name).toEqual({ bar: 2, progress: 3 / 7 });
      expect(attacks, name).toEqual([lead, lead]);
    });
  }
});

test.each([32_768, 32_769])("honors the aggregate cursor anchor budget with %i valid anchors", (total) => {
  const base = performance(48_000);
  const [bar] = base.bars;
  const remaining = base.cursor.slice(1);
  const count = total - remaining.reduce((sum, row) => sum + row.length, 0);
  const gcd = (a: number, b: number): number => (b === 0 ? a : gcd(b, a % b));
  const opening = Array.from({ length: count }, (_, index) => {
    const denominator = count - 1;
    const numerator = index * 4;
    const divisor = gcd(numerator, denominator);
    const onset =
      divisor === denominator ? String(numerator / divisor) : `${numerator / divisor}/${denominator / divisor}`;
    return [onset, Math.floor((bar.end * index) / denominator), index / denominator] as const;
  });
  const preview = { ...base, cursor: [opening, ...remaining] };
  withTransport(preview, false, (at, attacks) => {
    expect(at(0)).toMatchObject({ bar: 2, progress: 0 });
    const position = at(1440 + bar.end / 2);
    expect(position).toMatchObject({ bar: 2, progress: 0.5 });
    expect(position?.cursor?.anchors.length).toBe(total === 32_768 ? count : undefined);
    expect(attacks).toEqual([1440, 1440]);
  });
});

test("incomplete geometry or an unmatched drawn onset leaves only valid bar bounds", () => {
  const drawing = shown();
  const { layout, score } = drawing;
  const { geometry } = layout;
  const replaceGeometry = (change: Partial<typeof geometry>) => ({
    ...drawing,
    layout: { ...layout, geometry: { ...geometry, ...change } },
  });
  const bar = playingMeasure(drawing, 2, "guitar", 1);
  expect(bar?.box).toEqual({ x: 10, y: 17.5, width: 190, height: 80 });
  expect(playingMeasure(drawing, 1, "guitar", 1)).toBeNull();
  expect(playingMeasure(drawing, 2, "retired-staff", 1)).toBeNull();
  expect(playingMeasure(drawing, 2, "blank", 1)?.box.y).toBe(107.5);
  expect(playingMeasure(replaceGeometry({ lines: [geometry.lines[0] as LinesBox] }), 2, "guitar", 1)).toEqual({
    box: { x: 10, y: 17.5, width: 190, height: 25 },
    cells: [],
  });
  const missingCell = geometry.cells.filter(({ event }) => event !== "chord");
  expect(playingMeasure(replaceGeometry({ cells: missingCell }), 2, "guitar", 1)?.cells).toEqual([]);
  const invalidLines = geometry.lines.map((line) => ({ ...line, gap: 0 }));
  expect(playingMeasure(replaceGeometry({ lines: invalidLines }), 2, "guitar", 1)).toBeNull();
  expect(playingMeasure({ ...drawing, score: { ...score, parts: [] } }, 2, "guitar", 1)?.cells).toEqual([]);
  expect(paintedAnchors(bar?.cells ?? [], [first[0], first[1], first[3]])).toEqual([]);
});

test.each([
  { name: "disjoint TAB", left: 300, right: 400 },
  { name: "TAB starting after the first column", left: 50, right: 200 },
  { name: "TAB ending inside the final cell", left: 10, right: 170 },
])("uses only the staff bar tint with $name", ({ left, right }) => {
  const drawing = shown({ left, right });
  const bar = playingMeasure(drawing, 2, "guitar", 1);
  const x = playheadX(paintedAnchors(bar?.cells ?? [], first), 0);
  expect(x).toBeUndefined();
  expect(bar?.box).toEqual({ x: 10, y: 17.5, width: 190, height: 25 });
});

test("unequal linked spans keep the line when they cover the entire cell traversal", () => {
  const bar = playingMeasure(shown({ left: 35, right: 210 }), 2, "guitar", 1);
  const points = paintedAnchors(bar?.cells ?? [], first);
  expect(playheadX(points, 0)).toBe(40);
  expect(playheadX(points, 72_000)).toBe(130);
  expect(bar?.box).toEqual({ x: 35, y: 17.5, width: 165, height: 80 });
});

test("subpixel rounding in the linked bounds keeps the line at the column", () => {
  const bar = playingMeasure(shown({ left: 40 + 1e-9, right: 200 - 1e-9 }), 2, "guitar", 1);
  expect(playheadX(paintedAnchors(bar?.cells ?? [], first), 0)).toBe(40);
});

test("resolves real linked geometry at each zoom from a Rust page", async () => {
  const rust = startRust();
  const renderer = createAlphaTabRenderer();
  try {
    const editor = new Editor(rust);
    await editor.open("guitarDuo");
    const page = editor.state()?.page;
    if (!page) throw new Error("Missing Rust score window.");
    const first = page.score.parts[0];
    const second = page.score.parts[1];
    if (!first || !second) throw new Error("Missing the two guitars.");
    for (const scale of [0.75, 1, 2]) {
      for (const part of [first, second]) {
        const [staff] = part.staves;
        const score = { ...page.score, parts: [part] };
        const layout = await renderer.layout({ score, width: 900, scale });
        const drawing = { generation: 1, score, layout };
        if (!staff) throw new Error("Missing projected guitar staff.");
        for (const { number } of score.measures) {
          const bar = playingMeasure(drawing, number, staff.staff, page.voice);
          expect(bar?.cells.length, `bar ${number}, scale ${scale}`).toBeGreaterThan(0);
        }
      }
    }
  } finally {
    renderer.dispose();
    rust.end();
  }
});

const retirements = ["Stop", "error", "new session", "edit"];
test.each(retirements.flatMap((retirement) => [48_000, 44_100].map((rate) => ({ retirement, rate }))))(
  "retires the published cursor on $retirement at $rate Hz",
  async ({ retirement, rate }) => {
    const rust = startRust();
    const preview = vi.fn<(call: PreviewCall) => Promise<Preview>>();
    const submit = vi.fn(rust.submit);
    const editor = new Editor({ ...rust, preview, submit });
    let active: SilentOutput | undefined;
    vi.useFakeTimers();
    vi.stubGlobal(
      "AudioContext",
      class extends SilentOutput {
        constructor() {
          super(rate);
          active = this;
        }
      },
    );
    try {
      await editor.open("guitarDuo");
      await editor.perform({ do: "goto", bar: 2 });
      const before = editor.state();
      const part = before?.page.score.parts[0]?.part;
      if (!part) throw new Error("Missing the first Guitar Duo part.");
      preview.mockImplementation(async (call) => {
        const plan = performance(call.rate);
        const holds = plan.holds.map((hold) => ({ ...hold, part }));
        return { ...plan, session: call.session, revision: call.revision, holds };
      });
      await editor.play();
      const output = active;
      if (!output) throw new Error("Missing silent playback output.");
      const frame = performance(rate).cursor[0][2][1];
      output.currentTime = (Math.ceil(0.03 * rate) + frame) / rate;
      await vi.advanceTimersByTimeAsync(20);
      const playing = editor.playback();
      expect(playing).toMatchObject({ phase: "playing", cursor: { frame, occurrence: 0 } });
      expect(editor.state()).toBe(before);
      expect(preview).toHaveBeenCalledOnce();
      expect(submit).not.toHaveBeenCalled();

      const retiredTick = output.onstatechange;
      if (retirement === "Stop") editor.stopPlayback();
      else if (retirement === "new session") {
        await editor.open("guitarDuo");
        expect(editor.state()?.page.score.session).not.toBe(before?.page.score.session);
      } else if (retirement === "edit") {
        await editor.perform({ do: "rest" });
        expect(editor.state()?.page.score.revision).not.toBe(before?.page.score.revision);
        expect(submit).toHaveBeenCalledOnce();
      } else {
        output.state = "suspended";
        output.onstatechange?.();
      }
      const retired = editor.playback();
      expect(retired.phase).toBe(retirement === "error" ? "error" : "idle");
      expect(retired.cursor).toBeUndefined();
      expect(output.state).toBe("closed");

      retiredTick?.();
      await vi.advanceTimersByTimeAsync(40);
      expect(editor.playback()).toBe(retired);
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      editor.stopPlayback();
      vi.useRealTimers();
      vi.unstubAllGlobals();
      rust.end();
    }
  },
);
