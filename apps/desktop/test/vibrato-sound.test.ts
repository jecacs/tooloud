import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Player, type Preview, type PreviewCall } from "../src/playback/player.ts";

class Node {
  readonly connect = vi.fn();
  readonly disconnect = vi.fn();
}

class Gain extends Node {
  readonly gain = {
    value: 1,
    cancelScheduledValues: vi.fn(),
    setValueAtTime: vi.fn(),
    linearRampToValueAtTime: vi.fn(),
    exponentialRampToValueAtTime: vi.fn(),
  };
}

class Source extends Node {
  onended: (() => void) | null = null;
  readonly start = vi.fn();
  readonly stop = vi.fn();
}

class Oscillator extends Source {
  type = "sine";
  readonly frequency = { value: 0 };
  readonly detune = { value: 0 };
}

class BufferSource extends Source {
  buffer: { length: number; getChannelData: () => Float32Array } | null = null;
  loop = false;
}

class Output {
  static opened: Output[] = [];
  static rate = 48_000;
  static bufferWork = 0;
  static onControl: ((node: BufferSource, output: Output) => void) | undefined;

  readonly sampleRate = Output.rate;
  readonly destination = {};
  readonly channels = new Node();
  readonly oscillators: Oscillator[] = [];
  readonly sources: BufferSource[] = [];
  readonly buffers: BufferSource["buffer"][] = [];
  readonly gains: Gain[] = [];
  currentTime = 0;
  state = "suspended";
  onstatechange: (() => void) | null = null;

  constructor() {
    Output.opened.push(this);
  }

  async resume() {
    this.state = "running";
  }

  readonly close = vi.fn(async () => {
    this.state = "closed";
  });

  createChannelMerger() {
    return this.channels;
  }

  createGain() {
    const gain = new Gain();
    this.gains.push(gain);
    return gain;
  }

  createOscillator() {
    const oscillator = new Oscillator();
    this.oscillators.push(oscillator);
    return oscillator;
  }

  createBufferSource() {
    const source = new BufferSource();
    this.sources.push(source);
    Output.onControl?.(source, this);
    return source;
  }

  createBuffer(channels: number, length: number, rate: number) {
    expect(channels).toBe(1);
    expect(rate).toBe(this.sampleRate);
    this.currentTime += Output.bufferWork;
    const samples = new Float32Array(length);
    const buffer = { length, getChannelData: () => samples };
    this.buffers.push(buffer);
    return buffer;
  }
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", Output);
  Output.opened = [];
  Output.rate = 48_000;
  Output.bufferWork = 0;
  Output.onControl = undefined;
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function fixture({ session, revision, rate }: PreviewCall): Preview {
  return {
    session,
    revision,
    rate,
    endFrame: 48_000,
    bars: [{ number: 1, start: 0, end: 48_000 }],
    holds: [
      { part: "guitar", key: 64, velocity: 80, start: 0, end: 24_000, vibrato: "wide", tremoloBarVibrato: "slight" },
      { part: "guitar", key: 64, velocity: 80, start: 0, end: 24_000, tremoloBarVibrato: "slight" },
      { part: "other", key: 64, velocity: 80, start: 0, end: 24_000 },
      { part: "guitar", key: 64, velocity: 80, start: 0, end: 2_880, dead: true },
    ],
  };
}

function output(): Output {
  const active = Output.opened.at(-1);
  if (!active) throw new Error("Missing audio output.");
  return active;
}

test.each([
  { mode: "compatibility", expression: "none", accepts: true },
  { mode: "compatibility", expression: "note inside", accepts: false },
  { mode: "compatibility", expression: "bar inside", accepts: false },
  { mode: "compatibility", expression: "bar outside", accepts: false },
  { mode: "integral", expression: "note inside", accepts: true },
  { mode: "fractional", expression: "bar inside", accepts: true },
] as const)("$mode loop with $expression has admission $accepts", async ({ mode, expression, accepts }) => {
  const state = vi.fn();
  const player = new Player(async ({ session, revision, rate, practice }) => {
    if (!practice) throw new Error("Missing practice request.");
    const receipt = { ...practice, first: 0, last: 0, peak: 1 };
    return {
      session,
      revision,
      rate,
      endFrame: 96_000,
      bars: [
        { number: 1, start: 0, end: 48_000 },
        { number: 2, start: 48_000, end: 96_000 },
      ],
      holds: [
        {
          part: "guitar",
          key: 64,
          velocity: 80,
          start: 0,
          end: 24_000,
          ...(expression === "note inside" && { vibrato: "wide" }),
          ...(expression === "bar inside" && { tremoloBarVibrato: "slight" }),
        },
        {
          part: "guitar",
          key: 64,
          velocity: 80,
          start: 50_000,
          end: 72_000,
          ...(expression === "bar outside" && { tremoloBarVibrato: "wide" }),
        },
      ],
      practice:
        mode === "fractional"
          ? {
              ...receipt,
              mode,
              phase: {
                whole: 48_000,
                increment: 1,
                denominator: 3,
                bars: [0, 1],
                holds: [
                  [0, 2],
                  [0, 0],
                ],
              },
            }
          : { ...receipt, mode },
    };
  }, state);
  try {
    await player.play("s", "0", 1, true, mode === "fractional" ? 70 : 100);
    const active = output();
    if (accepts) {
      expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing", bar: 1 }));
      expect(state.mock.lastCall?.[0].compatibility).toBe(mode === "compatibility" ? true : undefined);
      expect(active.oscillators).toHaveLength(1);
      expect(active.oscillators[0]?.start).toHaveBeenCalledExactlyOnceWith(0.03);
      if (expression === "none") {
        expect(active.buffers).toEqual([]);
        expect(active.sources).toEqual([]);
      } else {
        expect(active.buffers).toHaveLength(1);
        expect(active.sources[0]?.connect).toHaveBeenCalledExactlyOnceWith(active.oscillators[0]?.detune);
      }
    } else {
      expect(state).toHaveBeenLastCalledWith(
        expect.objectContaining({
          phase: "error",
          message: "MIDI preview returned invalid practice timing.",
        }),
      );
      expect(active.gains).toEqual([]);
      expect(active.oscillators).toEqual([]);
      expect(active.buffers).toEqual([]);
      expect(active.sources).toEqual([]);
      expect(active.close).toHaveBeenCalledOnce();
    }
  } finally {
    player.dispose();
  }
});

test("a shared gesture moves each pitched sibling while its own vibrato adds to one voice only", async () => {
  const state = vi.fn();
  const player = new Player(async (call) => fixture(call), state);
  try {
    await player.play("s", "0", 1, false);
    expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing" }));
    const { oscillators, sources } = output();
    const [combined, shared, dead] = sources;
    expect(oscillators.map(({ type }) => type)).toEqual(["triangle", "triangle", "triangle"]);
    expect(combined?.connect).toHaveBeenCalledExactlyOnceWith(oscillators[0]?.detune);
    expect(shared?.connect).toHaveBeenCalledExactlyOnceWith(oscillators[1]?.detune);
    expect(dead?.connect).toHaveBeenCalledTimes(1);
    expect(dead?.loop).toBe(false);
    expect(dead?.buffer?.length).toBe(2880);
    expect(combined?.start).toHaveBeenCalledExactlyOnceWith(0.03, 0);
    expect(shared?.start).toHaveBeenCalledExactlyOnceWith(0.03, 0);
    expect(combined?.stop).toHaveBeenCalledExactlyOnceWith(0.53);
    expect(shared?.stop).toHaveBeenCalledExactlyOnceWith(0.53);
    expect(combined?.buffer?.getChannelData()[0]).toBe(0);
    expect(combined?.buffer?.getChannelData()[2400]).toBeCloseTo(58.7764, 3);
    expect(shared?.buffer?.getChannelData()[2400]).toBeCloseTo(23.7764, 3);
  } finally {
    player.dispose();
  }
});

test.each([
  { vibrato: null },
  { vibrato: undefined },
  { vibrato: "off" },
  { vibrato: ["wide"] },
  { tremoloBarVibrato: 1 },
  { tremolo_bar_vibrato: "wide" },
  { tremoloBarVibrato: "Wide" },
  { tremoloBarVibrato: null },
  { tremoloBarVibrato: undefined },
])("rejects malformed expression %j before constructing the graph", async (malformed) => {
  const state = vi.fn();
  const player = new Player(async (call) => {
    const base = fixture(call);
    return { ...base, holds: [{ ...base.holds[0], ...malformed }] } as Preview;
  }, state);
  await player.play("s", "0", 1, false);
  expect(state).toHaveBeenLastCalledWith(
    expect.objectContaining({ phase: "error", message: expect.stringMatching(/invalid performance timeline/) }),
  );
  expect(output().gains).toEqual([]);
  expect(output().sources).toEqual([]);
  expect(output().close).toHaveBeenCalledOnce();
});

test.each(["vibrato", "tremoloBarVibrato"] as const)("refuses Dead with only %s", async (expression) => {
  for (const [dead, vibrato] of [
    [false, false],
    [true, false],
    [false, true],
    [true, true],
  ]) {
    const state = vi.fn();
    const player = new Player(async (call) => {
      const base = fixture(call);
      const plain = base.holds[2];
      if (!plain) throw new Error("Missing the plain single-fault control");
      return {
        ...base,
        holds: [
          {
            ...plain,
            end: 2880,
            ...(dead ? { dead: true as const } : {}),
            ...(vibrato ? { [expression]: "slight" } : {}),
          },
        ],
      };
    }, state);
    try {
      await player.play("s", "0", 1, false);
      if (dead && vibrato) {
        expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "error" }));
        expect(output().gains).toEqual([]);
        expect(output().sources).toEqual([]);
        expect(output().close).toHaveBeenCalledOnce();
      } else {
        expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing" }));
        expect(output().oscillators).toHaveLength(dead ? 0 : 1);
        expect(output().sources).toHaveLength(dead || vibrato ? 1 : 0);
      }
    } finally {
      player.dispose();
    }
  }
});

async function reach(at: number) {
  const active = output();
  active.currentTime = at / active.sampleRate;
  await vi.advanceTimersByTimeAsync(20);
}

function phaseFixture({ session, revision, rate, practice }: PreviewCall, whole = 4800): Preview {
  if (!practice) throw new Error("Missing practice request.");
  const endFrame = 60_000 + whole;
  const beat = whole / 4;
  return {
    session,
    revision,
    rate,
    endFrame,
    bars: [
      { number: 1, start: 0, end: 60_000 },
      { number: 2, start: 60_000, end: endFrame },
    ],
    holds: [
      { part: "guitar", key: 64, velocity: 80, start: 4_800, end: endFrame, vibrato: "wide" },
      { part: "guitar", key: 64, velocity: 80, start: 62_100, end: 64_000, vibrato: "wide" },
    ],
    practice: {
      ...practice,
      mode: "fractional",
      first: 1,
      last: 1,
      peak: 2,
      phase: {
        whole,
        increment: 1,
        denominator: 3,
        bars: [1, 2],
        holds: [
          [2, 2],
          [0, 1],
        ],
        ...(practice.click && { beats: [[1, 0, 1, 1]] }),
      },
      ...(practice.click && { beats: [[60_000, 60_000 + beat, 60_000 + 2 * beat, 60_000 + 3 * beat]] }),
    },
  };
}

test.each([4200, 4500, 4800].flatMap((whole) => ([undefined, "both"] as const).map((click) => ({ whole, click }))))(
  "projects old and new attacks through three passes of $whole output frames with clicks $click",
  async ({ whole, click }) => {
    const state = vi.fn();
    const player = new Player(async (call) => phaseFixture(call, whole), state);
    try {
      await player.play("s", "0", 2, true, 70, click);
      const origin = 1440 + (click ? whole : 0);
      for (const relative of [1440 - origin, 0, whole, 2 * whole + 1]) await reach(origin + relative);
      expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing", bar: 2 }));
      const { sources, oscillators } = output();
      const controls = sources.filter(({ loop }) => loop).slice(0, 6);
      const asFrame = (seconds: number) => Math.round(seconds * 48_000);
      expect(
        controls.map(({ start }) => start.mock.calls.map(([when, age]) => [asFrame(when) - origin, asFrame(age)])),
      ).toEqual([
        [[0, 7200]],
        [[2100, 0]],
        [[whole, 7199]],
        [[whole + 2100, 0]],
        [[2 * whole + 1, 7200]],
        [[2 * whole + 2100, 0]],
      ]);
      expect(controls.map(({ stop }) => asFrame(stop.mock.calls[0]?.[0]) - origin)).toEqual([
        whole,
        4000,
        2 * whole + 1,
        whole + 4000,
        3 * whole + 1,
        2 * whole + 4001,
      ]);
      for (const [index, control] of controls.entries()) {
        expect(control.buffer).toBe(controls[0]?.buffer);
        expect(control.connect).toHaveBeenCalledExactlyOnceWith(oscillators[index]?.detune);
      }
      const strikes = sources.filter(({ loop }) => !loop);
      if (click) {
        const beat = whole / 4;
        expect(strikes.slice(0, 16).map(({ start }) => asFrame(start.mock.calls[0]?.[0]) - 1440)).toEqual([
          0,
          beat,
          2 * beat,
          3 * beat,
          whole,
          whole + beat,
          whole + 2 * beat,
          whole + 3 * beat,
          2 * whole,
          2 * whole + beat,
          2 * whole + 2 * beat,
          2 * whole + 3 * beat,
          3 * whole + 1,
          3 * whole + beat,
          3 * whole + 2 * beat + 1,
          3 * whole + 3 * beat + 1,
        ]);
        for (const strike of strikes) {
          expect(strike.start).toHaveBeenCalledWith(expect.any(Number));
          expect(strike.connect).toHaveBeenCalledExactlyOnceWith(output().gains[0]);
        }
      } else {
        expect(strikes).toEqual([]);
      }
    } finally {
      player.dispose();
    }
  },
);

test("uses the pre-clip age for an integral one-shot and resets the next attack", async () => {
  const player = new Player(async (call) => {
    const { practice: _phase, ...plain } = phaseFixture({
      ...call,
      practice: { percent: 70, startBar: 2, throughBar: 2 },
    });
    return plain;
  }, vi.fn());
  try {
    await player.play("s", "0", 2, false);
    expect(output().sources.map(({ start }) => start.mock.calls)).toEqual([
      [[1440 / 48_000, 7200 / 48_000]],
      [[3540 / 48_000, 0]],
    ]);
  } finally {
    player.dispose();
  }
});

test.each([
  null,
  [
    [3, 2],
    [0, 1],
  ],
  [[2, 2]],
  [
    [2, 2],
    [0, undefined],
  ],
])("rejects malformed phase hold tokens %j before preparing expressive nodes", async (holdTokens) => {
  const changed = vi.fn();
  const player = new Player(async (call) => {
    const preview = phaseFixture(call);
    if (preview.practice?.mode !== "fractional") throw new Error("Missing fractional fixture.");
    return {
      ...preview,
      practice: { ...preview.practice, phase: { ...preview.practice.phase, holds: holdTokens } },
    } as unknown as Preview;
  }, changed);
  await player.play("s", "0", 2, true, 70);
  expect(changed).toHaveBeenLastCalledWith(
    expect.objectContaining({
      phase: "error",
      message: "MIDI preview returned invalid practice timing.",
    }),
  );
  expect(output().gains).toEqual([]);
  expect(output().buffers).toEqual([]);
  expect(output().close).toHaveBeenCalledOnce();
});

test("prepares all eight shapes before the quiet lead at 192 kHz and reuses a duplicate shape", async () => {
  Output.rate = 192_000;
  Output.bufferWork = 0.006;
  const widths = [undefined, "slight", "wide"] as const;
  const holds = widths.flatMap((vibrato) =>
    widths.map((tremoloBarVibrato) => ({
      part: "guitar",
      key: 64,
      velocity: 80,
      start: 0,
      end: 24_000,
      ...(vibrato && { vibrato }),
      ...(tremoloBarVibrato && { tremoloBarVibrato }),
    })),
  );
  const last = holds.at(-1);
  if (!last) throw new Error("Missing duplicate shape.");
  const state = vi.fn();
  const player = new Player(async (call) => ({ ...fixture(call), holds: [...holds, last] }), state);
  try {
    await player.play("s", "0", 1, false);
    const { buffers, sources, oscillators } = output();
    expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing" }));
    expect(buffers.map((buffer) => buffer?.length)).toEqual(new Array(8).fill(192_000));
    expect(new Set(sources.map(({ buffer }) => buffer)).size).toBe(8);
    expect(sources.at(-1)?.buffer).toBe(sources.at(-2)?.buffer);
    expect(oscillators).toHaveLength(10);
    for (const signal of [...sources, ...oscillators]) {
      expect(signal.start.mock.calls[0]?.[0]).toBe(0.078);
    }
  } finally {
    player.dispose();
  }
});

test("a cold cache that exhausts the Play deadline admits no graph", async () => {
  Output.bufferWork = 6;
  vi.spyOn(performance, "now").mockImplementation(() => (Output.opened.at(-1)?.currentTime ?? 0) * 1000);
  const state = vi.fn();
  const player = new Player(async (call) => fixture(call), state);
  await player.play("s", "0", 1, false);
  expect(state).toHaveBeenLastCalledWith(
    expect.objectContaining({
      phase: "error",
      message: "Audio preview did not start in time.",
    }),
  );
  expect(output().buffers).toHaveLength(1);
  expect(output().gains).toEqual([]);
  expect(output().close).toHaveBeenCalledOnce();
});

test.each(["connect throws", "start throws", "carrier throws", "Stop during start", "dispose during start"] as const)(
  "retires an incomplete expressive graph when %s",
  async (failure) => {
    const state = vi.fn();
    const player = new Player(async (call) => fixture(call), state);
    const fault = () => {
      throw new Error(failure);
    };
    Output.onControl = (source, active) => {
      if (failure === "connect throws") source.connect.mockImplementationOnce(fault);
      if (failure === "start throws") source.start.mockImplementationOnce(fault);
      if (failure === "carrier throws") active.oscillators[0]?.start.mockImplementationOnce(fault);
      if (failure === "Stop during start") source.start.mockImplementationOnce(() => player.stop());
      if (failure === "dispose during start") source.start.mockImplementationOnce(() => player.dispose());
    };
    try {
      await player.play("s", "0", 1, false);
      const active = output();
      const [control] = active.sources;
      const [carrier] = active.oscillators;
      expect(active.sources).toHaveLength(1);
      expect(active.oscillators).toHaveLength(1);
      expect(control?.disconnect).toHaveBeenCalledOnce();
      expect(carrier?.disconnect).toHaveBeenCalledOnce();
      expect(control?.stop).toHaveBeenCalledTimes(Number(failure !== "connect throws"));
      expect(carrier?.stop).toHaveBeenCalledTimes(Number(failure === "carrier throws"));
      expect(active.close).toHaveBeenCalledOnce();
      expect(state).not.toHaveBeenCalledWith(expect.objectContaining({ phase: "playing" }));
      expect(state).toHaveBeenLastCalledWith(
        expect.objectContaining({
          phase: failure.endsWith("throws") ? "error" : failure.startsWith("Stop") ? "idle" : "starting",
        }),
      );
      for (const gain of active.gains) expect(gain.disconnect).toHaveBeenCalledOnce();
    } finally {
      player.dispose();
    }
  },
);

test("retirement, replacement and interruption keep old callbacks out of the next marked output", async () => {
  const state = vi.fn();
  const player = new Player(async (call) => fixture(call), state);
  try {
    await player.play("s", "0", 1, false);
    const first = output();
    const [ended, replacement] = first.oscillators;
    const stale = replacement?.onended;
    ended?.onended?.();
    expect(first.sources[0]?.disconnect).toHaveBeenCalledOnce();
    expect(first.sources[0]?.stop).toHaveBeenCalledExactlyOnceWith(0.53);
    await player.play("new-tab", "1", 1, false);
    const next = output();
    stale?.();
    expect(first.sources[1]?.disconnect).toHaveBeenCalledOnce();
    expect(first.sources[1]?.stop.mock.calls).toEqual([[0.53], []]);
    expect(first.close).toHaveBeenCalledOnce();
    expect(next.sources[0]?.disconnect).not.toHaveBeenCalled();
    next.state = "interrupted";
    next.onstatechange?.();
    expect(state).toHaveBeenLastCalledWith(
      expect.objectContaining({ phase: "error", message: "Audio output was interrupted." }),
    );
    for (const control of next.sources.slice(0, 2)) {
      expect(control.disconnect).toHaveBeenCalledOnce();
      expect(control.stop.mock.calls).toEqual([[0.53], []]);
    }
    expect(next.close).toHaveBeenCalledOnce();
  } finally {
    player.dispose();
  }
});

test("256 queued expressive voices own at most one control each and replenish on the output clock", async () => {
  const player = new Player(
    async (call) => ({
      ...fixture(call),
      holds: Array.from({ length: 300 }, (_, index) => ({
        part: "guitar",
        key: 64,
        velocity: 80,
        start: index * 10,
        end: index * 10 + 5,
        vibrato: "wide",
      })),
    }),
    vi.fn(),
  );
  try {
    await player.play("s", "0", 1, false);
    const { sources, oscillators, buffers } = output();
    expect(oscillators).toHaveLength(256);
    expect(sources).toHaveLength(256);
    expect(buffers).toHaveLength(1);
    await reach(3440);
    expect(oscillators).toHaveLength(300);
    expect(sources).toHaveLength(300);
    expect(buffers).toHaveLength(1);
    expect(sources.slice(0, 200).every(({ disconnect }) => disconnect.mock.calls.length === 1)).toBe(true);
    expect(sources.slice(200).every(({ disconnect }) => disconnect.mock.calls.length === 0)).toBe(true);
  } finally {
    player.dispose();
  }
});

test("a stale marked reply after Stop cannot populate either graph or the next cache", async () => {
  let answerOld: ((value: Preview) => void) | undefined;
  let requestOld: PreviewCall | undefined;
  const state = vi.fn();
  const player = new Player(async (call) => {
    if (call.session === "new-tab") return fixture(call);
    requestOld = call;
    return new Promise<Preview>((resolve) => {
      answerOld = resolve;
    });
  }, state);
  try {
    const pending = player.play("old-tab", "0", 1, false);
    await vi.waitFor(() => expect(answerOld).toBeDefined());
    const previous = output();
    player.stop();
    await player.play("new-tab", "1", 1, false);
    const current = output();
    if (!answerOld || !requestOld) throw new Error("Missing stale request.");
    answerOld(fixture(requestOld));
    await pending;
    expect(previous.close).toHaveBeenCalledOnce();
    expect(previous.buffers).toEqual([]);
    expect(previous.gains).toEqual([]);
    expect(current.buffers).toHaveLength(3);
    expect(current.sources[0]?.disconnect).not.toHaveBeenCalled();
    expect(state).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing" }));
  } finally {
    player.dispose();
  }
});
