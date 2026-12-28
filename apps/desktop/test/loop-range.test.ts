import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { currentStop, Editor } from "../src/editor/editor.ts";
import type { Preview, PreviewCall } from "../src/playback/player.ts";
import { transportFor } from "../src/playback/transport.ts";
import type { Page, SessionPort } from "../src/session/protocol.ts";
import { integralPreview } from "./preview-fixture.ts";

class SilentOutput {
  static opened: SilentOutput[] = [];

  readonly destination = {};
  readonly voices: { start?: number; end?: number }[] = [];
  graphNodes = 0;
  currentTime = 0;
  state = "suspended";

  constructor(readonly sampleRate = 48_000) {
    SilentOutput.opened.push(this);
  }

  async resume() {
    this.state = "running";
  }

  async close() {
    this.state = "closed";
  }

  createChannelMerger() {
    this.graphNodes += 1;
    return { connect() {}, disconnect() {} };
  }

  createGain() {
    this.graphNodes += 1;
    const noop = () => {};
    return {
      connect: noop,
      disconnect: noop,
      gain: {
        value: 0,
        cancelScheduledValues: noop,
        setValueAtTime: noop,
        linearRampToValueAtTime: noop,
        exponentialRampToValueAtTime: noop,
      },
    };
  }

  createOscillator() {
    const voice: SilentOutput["voices"][number] = {};
    this.voices.push(voice);
    return {
      frequency: { value: 0 },
      connect() {},
      disconnect() {},
      start: (time: number) => {
        voice.start = Math.round(time * this.sampleRate);
      },
      stop: (time?: number) => {
        if (time !== undefined) voice.end = Math.round(time * this.sampleRate);
      },
    };
  }
}

function page(session = "test-a"): Page {
  const measures = [1, 2, 3, 4].map((number) => ({ number, measure: `bar-${number}`, meter: { beats: 4, unit: 4 } }));
  const value = { base: "whole", dots: 0, tuplet: null } as const;
  const open = { step: "E", alteration: 0, octave: 4 } as const;
  return {
    score: {
      session,
      revision: "0",
      measureCount: measures.length,
      measures,
      parts: [
        {
          part: "guitar",
          instrument: { kind: "fretted", strings: [{ string: 1, open, midi: 64 }], highestFret: 22, capo: 0 },
          staves: [
            {
              staff: "staff",
              bars: measures.map(({ measure }) => ({
                measure,
                clef: "trebleOctaveDown",
                writtenKey: 0,
                ladder: [],
                voices: [{ voice: 1, cells: [{ kind: "space", onset: "0", value }] }],
              })),
            },
          ],
        },
      ],
    },
    lastOperation: null,
    staff: "staff",
    voice: 1,
    stops: measures.map(({ measure, number }) => ({
      measure,
      number,
      onset: "0",
      beat: "1",
      cell: 0,
      within: 0,
      event: null,
    })),
    caret: 0,
    canUndo: false,
    canRedo: false,
  };
}

function plan(call: PreviewCall, numbers = [1, 2, 3, 4], widths = numbers.map(() => call.rate * 2)): Preview {
  let endFrame = 0;
  const bars = numbers.map((number, index) => {
    const start = endFrame;
    endFrame += Number(widths[index]);
    return { number, start, end: endFrame };
  });
  return {
    ...integralPreview(call, bars, 1),
    endFrame,
    bars,
    holds: bars.map(({ start, number }) => ({
      part: "guitar",
      key: 60 + number,
      velocity: 80,
      start,
      end: start + 1200,
    })),
  };
}

function fixture(prepare: NonNullable<SessionPort["preview"]> = async (call) => plan(call)) {
  const first = page();
  const next = page("test-b");
  const port = {
    open: vi.fn<SessionPort["open"]>().mockResolvedValueOnce(first).mockResolvedValueOnce(next),
    preview: vi.fn(prepare),
    read: vi.fn<SessionPort["read"]>().mockRejectedValue(new Error("Unexpected read")),
    submit: vi.fn<SessionPort["submit"]>().mockRejectedValue(new Error("Unexpected score mutation")),
  };
  return { editor: new Editor(port), port, first };
}

async function select(editor: Editor, from: number, to: number) {
  const score = editor.state()?.page.score;
  const anchor = score?.measures.find(({ number }) => number === from);
  const focus = score?.measures.find(({ number }) => number === to);
  if (!score || !anchor || !focus) throw new Error("Missing range in the control page.");
  await editor.selectBars(anchor, focus, score);
}

function output(): SilentOutput {
  const context = SilentOutput.opened.at(-1);
  if (!context) throw new Error("Audio was never requested.");
  return context;
}

beforeEach(() => {
  SilentOutput.opened = [];
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", SilentOutput);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test.each([
  { range: [2, 2] as const, loop: true, startsAt: 2 },
  { range: [2, 3] as const, loop: true, startsAt: 2 },
  { range: [3, 2] as const, loop: true, startsAt: 2 },
  { range: null, loop: true, startsAt: 1 },
  { range: [2, 3] as const, loop: false, startsAt: 1 },
])("Play with selection $range and Loop $loop starts at bar $startsAt", async ({ range, loop, startsAt }) => {
  const { editor, port, first } = fixture();
  await editor.open("longGuitar");
  if (range) await select(editor, range[0], range[1]);
  if (loop) editor.toggleLoop();
  const before = editor.state();
  if (!before) throw new Error("The control score did not open.");
  expect(currentStop(before).number).toBe(1);

  await editor.play();
  expect(editor.playback()).toMatchObject({ phase: "playing", bar: startsAt, progress: 0, loop });
  if (loop) {
    expect(editor.playback().loopTarget).toMatchObject({
      session: "test-a",
      revision: "0",
      from: { number: startsAt },
      to: { number: range ? Math.max(...range) : 1 },
    });
  } else {
    expect(editor.playback().loopTarget).toBeUndefined();
  }
  expect(editor.state()).toBe(before);
  expect(port.preview).toHaveBeenCalledExactlyOnceWith({
    session: first.score.session,
    revision: "0",
    rate: 48_000,
    ...(loop ? { practice: { percent: 100, startBar: startsAt, throughBar: range ? Math.max(...range) : 1 } } : {}),
  });
  expect(port.read).not.toHaveBeenCalled();
  expect(port.submit).not.toHaveBeenCalled();
  editor.stopPlayback();
  expect(output().state).toBe("closed");
  expect(vi.getTimerCount()).toBe(0);
});

test("the two-bar transport reports bar 2 with zero progress at each wrap", () => {
  const context = new SilentOutput();
  const preview = plan({ session: "test-a", revision: "0", rate: 48_000 });
  const transport = transportFor(context as unknown as BaseAudioContext, preview, 2, { throughBar: 3 });
  const samples = [
    { frame: 1440, bar: 2 },
    { frame: 97_440, bar: 3 },
    { frame: 193_440, bar: 2 },
    { frame: 289_440, bar: 3 },
    { frame: 385_440, bar: 2 },
  ];
  try {
    transport.update();
    for (const { frame, bar } of samples) {
      // Service the scheduler shortly before each expected attack.
      context.currentTime = (frame - 1) / 48_000;
      transport.update();
      context.currentTime = frame / 48_000;
      expect(transport.update()).toEqual({ bar, progress: 0 });
    }
  } finally {
    transport.dispose();
  }
});

test.each([
  { rate: 48_000, first: 96_000, second: 96_000, lead: 1440, wrap: 193_440 },
  { rate: 44_100, first: 88_200, second: 44_100, lead: 1323, wrap: 133_623 },
])(
  "clips a held chord once per pass across unequal or equal bars at $rate Hz",
  ({ rate, first, second, lead, wrap }) => {
    const context = new SilentOutput(rate);
    const entry = 2000;
    const exit = entry + first + second;
    const timeline = plan(
      { session: "test-a", revision: "0", rate },
      [1, 2, 3, 2, 3],
      [entry, first, second, entry, entry],
    );
    const performance = {
      ...timeline,
      holds: [
        { part: "guitar", key: 64, velocity: 80, start: 5, end: exit + 2 },
        { part: "guitar", key: 64, velocity: 70, start: 10, end: exit - 500 },
        { part: "guitar", key: 67, velocity: 75, start: exit, end: exit + 2000 },
      ],
    };
    const transport = transportFor(context as unknown as BaseAudioContext, performance, 2, { throughBar: 3 });
    const position = (frame: number) => {
      context.currentTime = frame / rate;
      return transport.update();
    };
    const length = first + second;
    try {
      expect(position(0)).toEqual({ bar: 2, progress: 0 });
      for (const start of [lead, wrap, wrap + length]) {
        expect(position(start)).toEqual({ bar: 2, progress: 0 });
        expect(position(start + first - 1)).toEqual({ bar: 2, progress: (first - 1) / first });
        expect(position(start + first)).toEqual({ bar: 3, progress: 0 });
        expect(position(start + length - 1)).toEqual({ bar: 3, progress: (second - 1) / second });
      }
      const starts = [lead, wrap, wrap + length, wrap + 2 * length];
      expect(context.voices).toEqual(
        starts.flatMap((start) => [
          { start, end: start + length },
          { start, end: start + length - 500 },
        ]),
      );
    } finally {
      transport.dispose();
    }
  },
);

test("plays through a silent selected bar before a sounding one", () => {
  const context = new SilentOutput();
  const timeline = plan({ session: "test-a", revision: "0", rate: 48_000 });
  const performance = { ...timeline, holds: timeline.holds.filter(({ key }) => key !== 62) };
  const transport = transportFor(context as unknown as BaseAudioContext, performance, 2, { throughBar: 3 });
  try {
    expect(transport.update()).toEqual({ bar: 2, progress: 0 });
    expect(context.voices).toHaveLength(0);
    context.currentTime = 97_439 / 48_000;
    expect(transport.update()).toEqual({ bar: 2, progress: 95_999 / 96_000 });
    expect(context.voices).toEqual([{ start: 97_440, end: 98_640 }]);
    context.currentTime = 97_440 / 48_000;
    expect(transport.update()).toEqual({ bar: 3, progress: 0 });
  } finally {
    transport.dispose();
  }
});

test.each([
  { name: "all-silent selection", start: 2, end: 3, numbers: [1, 2, 3], hold: [0, 1000], message: /no sounding notes/ },
  {
    name: "one-frame cut",
    start: 2,
    end: 3,
    numbers: [1, 2, 3, 4],
    hold: [287_999, 300_000],
    message: /one output frame/,
  },
  {
    name: "a later contiguous repeat",
    start: 2,
    end: 3,
    numbers: [1, 2, 1, 2, 3],
    hold: [96_000, 97_000],
    message: /not consecutive from the first performed bar 2/,
  },
  {
    name: "an unperformed last bar",
    start: 2,
    end: 3,
    numbers: [1, 2],
    hold: [96_000, 97_000],
    message: /not consecutive from the first performed bar 2/,
  },
])("reports $name through the editor before constructing a graph", async ({ start, end, numbers, hold, message }) => {
  const { editor } = fixture(async (call) => ({
    ...plan(call, numbers),
    holds: [{ part: "guitar", key: 64, velocity: 80, start: Number(hold[0]), end: Number(hold[1]) }],
  }));
  await editor.open("longGuitar");
  await select(editor, start, end);
  editor.toggleLoop();
  await editor.play();
  expect(editor.playback()).toMatchObject({ phase: "error", message: expect.stringMatching(message) });
  expect(editor.playback().loopTarget).toBeUndefined();
  expect(output().graphNodes).toBe(0);
  expect(output().voices).toHaveLength(0);
  expect(output().state).toBe("closed");
  expect(vi.getTimerCount()).toBe(0);
});

test("accepts a 64-bar range and refuses 65 before creating a graph", () => {
  const context = new SilentOutput();
  const timeline = plan(
    { session: "test-a", revision: "0", rate: 48_000 },
    Array.from({ length: 65 }, (_, index) => index + 1),
  );
  const factory = (throughBar: number) =>
    transportFor(context as unknown as BaseAudioContext, timeline, 1, { throughBar });
  expect(() => factory(65)).toThrow(/1 and 64 bars/);
  expect(context.graphNodes).toBe(0);
  const transport = factory(64);
  try {
    expect(transport.update()).toEqual({ bar: 1, progress: 0 });
  } finally {
    transport.dispose();
  }
});

test("retains the captured endpoints through startup and playback, then uses the next selection", async () => {
  let release = () => {};
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  const { editor, port } = fixture(async (call) => {
    await wait;
    return plan(call);
  });
  await editor.open("longGuitar");
  await select(editor, 3, 2);
  editor.toggleLoop();
  const starting = editor.play();
  await vi.advanceTimersByTimeAsync(0);
  const target = editor.playback().loopTarget;
  expect(editor.playback().phase).toBe("starting");
  expect(target).toMatchObject({
    session: "test-a",
    revision: "0",
    from: { measure: "bar-2", number: 2 },
    to: { measure: "bar-3", number: 3 },
  });
  expect(Object.isFrozen(target)).toBe(true);
  await select(editor, 3, 3);
  release();
  await starting;
  expect(editor.playback()).toMatchObject({ phase: "playing", bar: 2 });
  expect(editor.playback().loopTarget).toBe(target);
  await select(editor, 1, 1);
  const editedSelection = editor.state();

  for (const [frame, bar] of [
    [97_439, 2],
    [97_440, 3],
    [193_439, 3],
    [193_440, 2],
  ] as const) {
    output().currentTime = frame / 48_000;
    await vi.advanceTimersByTimeAsync(20);
    expect(editor.playback()).toMatchObject({ phase: "playing", bar });
    expect(editor.playback().loopTarget).toBe(target);
  }
  expect(editor.state()).toBe(editedSelection);
  expect(port.preview).toHaveBeenCalledOnce();
  expect(port.submit).not.toHaveBeenCalled();
  expect(port.read).not.toHaveBeenCalled();
  editor.stopPlayback();
  expect(editor.playback()).toMatchObject({ phase: "idle", loop: true });
  expect(editor.playback().loopTarget).toBeUndefined();

  await editor.play();
  expect(editor.playback()).toMatchObject({ phase: "playing", bar: 1, loopTarget: { to: { number: 1 } } });
  editor.stopPlayback();
  expect(vi.getTimerCount()).toBe(0);
});

test.each(["Stop", "session replacement"])(
  "$s releases a waiting loop and ignores its late response",
  async (retirement) => {
    let release = () => {};
    const wait = new Promise<void>((resolve) => {
      release = resolve;
    });
    const { editor, port } = fixture(async (call) => {
      if (call.session === "test-a") await wait;
      return plan(call);
    });
    await editor.open("longGuitar");
    await select(editor, 2, 3);
    editor.toggleLoop();
    const first = editor.play();
    await vi.advanceTimersByTimeAsync(0);
    expect(port.preview).toHaveBeenCalledExactlyOnceWith({
      session: "test-a",
      revision: "0",
      rate: 48_000,
      practice: { percent: 100, startBar: 2, throughBar: 3 },
    });
    const retired = output();

    if (retirement === "Stop") editor.stopPlayback();
    else await editor.open("guitar");
    await first;
    expect(editor.playback()).toMatchObject({ phase: "idle", loop: true });
    expect(editor.playback().loopTarget).toBeUndefined();
    expect(retired.state).toBe("closed");
    expect(vi.getTimerCount()).toBe(0);

    if (retirement === "session replacement") {
      await editor.play();
      expect(editor.playback()).toMatchObject({ phase: "playing", bar: 1, loopTarget: { session: "test-b" } });
    }
    const current = editor.playback();
    release();
    await vi.advanceTimersByTimeAsync(0);
    expect(editor.playback()).toBe(current);
    expect(retired.graphNodes).toBe(0);
    expect(port.submit).not.toHaveBeenCalled();
    editor.stopPlayback();
    expect(vi.getTimerCount()).toBe(0);
  },
);
