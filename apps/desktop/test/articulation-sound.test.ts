import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Player, type Preview, type PreviewCall, type PreviewHold } from "../src/playback/player.ts";
import { integralPreview } from "./preview-fixture.ts";

class Gain {
  readonly gain = {
    value: 1,
    cancelScheduledValues: vi.fn(),
    setValueAtTime: vi.fn(),
    linearRampToValueAtTime: vi.fn(),
    exponentialRampToValueAtTime: vi.fn(),
  };
  readonly connect = vi.fn();
  readonly disconnect = vi.fn();
}

class Source {
  onended: (() => void) | null = null;
  readonly connect = vi.fn();
  readonly disconnect = vi.fn();
  readonly start = vi.fn();
  readonly stop = vi.fn<(when?: number) => void>();
}

class Oscillator extends Source {
  type = "sine";
  readonly frequency = { value: 0 };
}

class NoiseSource extends Source {
  buffer: NoiseBuffer | null = null;
}

class NoiseBuffer {
  readonly samples: Float32Array;

  constructor(
    readonly channels: number,
    readonly length: number,
    readonly rate: number,
  ) {
    this.samples = new Float32Array(length);
  }

  getChannelData(channel: number): Float32Array {
    expect(channel).toBe(0);
    return this.samples;
  }
}

class Output {
  static opened: Output[] = [];
  static rate = 48_000;
  static failOnSecondStop = false;
  static failOnEnvelope = false;

  readonly gains: Gain[] = [];
  readonly oscillators: Oscillator[] = [];
  readonly strokes: NoiseSource[] = [];
  readonly buffers: NoiseBuffer[] = [];
  readonly sampleRate = Output.rate;
  readonly destination = {};
  state = "suspended";
  currentTime = 0;
  onstatechange: (() => void) | null = null;

  constructor() {
    Output.opened.push(this);
  }

  readonly resume = vi.fn(async () => {
    this.state = "running";
  });

  readonly close = vi.fn(async () => {
    this.state = "closed";
  });

  createChannelMerger() {
    return { connect: vi.fn(), disconnect: vi.fn() };
  }

  createGain(): Gain {
    if (Output.failOnEnvelope && this.strokes.length > 0) throw new Error("Cannot create envelope.");
    const gain = new Gain();
    this.gains.push(gain);
    return gain;
  }

  createOscillator(): Oscillator {
    const source = new Oscillator();
    this.oscillators.push(source);
    return source;
  }

  createBufferSource(): NoiseSource {
    const source = new NoiseSource();
    this.strokes.push(source);
    if (Output.failOnSecondStop && this.strokes.length === 2) {
      source.stop.mockImplementation((when) => {
        if (when !== undefined) throw new Error("Cannot schedule stroke release.");
      });
    }
    return source;
  }

  createBuffer(channels: number, length: number, rate: number): NoiseBuffer {
    const buffer = new NoiseBuffer(channels, length, rate);
    this.buffers.push(buffer);
    return buffer;
  }

  static latest(): Output {
    const output = Output.opened.at(-1);
    if (!output) throw new Error("Preview did not open an output.");
    return output;
  }
}

const onset = (key: number, end: number, velocity = 80): PreviewHold => ({
  part: "guitar",
  key,
  velocity,
  start: 0,
  end,
});
const dead = (key: number, end: number, velocity = 80) => ({ ...onset(key, end, velocity), dead: true as const });

function oneBar(call: PreviewCall, holds: readonly PreviewHold[]): Preview {
  const endFrame = call.rate * 2;
  return {
    session: call.session,
    revision: call.revision,
    rate: call.rate,
    endFrame,
    bars: [{ number: 1, start: 0, end: endFrame }],
    holds,
  };
}

async function reach(output: Output, frame: number) {
  output.currentTime = frame / output.sampleRate;
  await vi.advanceTimersByTimeAsync(20);
}

beforeEach(() => {
  Output.opened = [];
  Output.rate = 48_000;
  Output.failOnSecondStop = false;
  Output.failOnEnvelope = false;
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", Output);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test.each([
  { rate: 44_100, secondKey: 67, maxStroke: 2646 },
  { rate: 48_000, secondKey: 64, maxStroke: 2880 },
])(
  "schedules two separate Dead strokes beside a ringing unison at $rate Hz",
  async ({ rate, secondKey, maxStroke }) => {
    Output.rate = rate;
    const player = new Player(
      async (call) => oneBar(call, [onset(64, rate / 2), dead(64, rate), dead(secondKey, 300, 112)]),
      vi.fn(),
    );
    player.setLevel(0.5);
    await player.play("s1", "3", 1, false);
    const output = Output.latest();
    const lead = Math.ceil(0.03 * rate);
    expect(output.gains[0]?.gain.value).toBeCloseTo(0.06 / Math.sqrt(3));
    expect(output.oscillators).toHaveLength(1);
    expect(output.oscillators[0]?.frequency.value).toBeCloseTo(329.6276);
    expect(output.oscillators[0]?.stop).toHaveBeenCalledExactlyOnceWith((lead + rate / 2) / rate);

    expect(output.strokes).toHaveLength(2);
    const [first, second] = output.strokes;
    expect(first).not.toBe(second);
    expect(output.buffers).toHaveLength(1);
    const buffer = output.buffers[0];
    expect(first?.buffer).toBe(buffer);
    expect(second?.buffer).toBe(buffer);
    expect(buffer).toMatchObject({ channels: 1, length: maxStroke, rate });
    expect(first?.start).toHaveBeenCalledExactlyOnceWith(lead / rate);
    expect(first?.stop).toHaveBeenCalledExactlyOnceWith((lead + maxStroke) / rate);
    expect(second?.start).toHaveBeenCalledExactlyOnceWith(lead / rate);
    expect(second?.stop).toHaveBeenCalledExactlyOnceWith((lead + 300) / rate);
    expect(output.gains[4]?.gain.linearRampToValueAtTime.mock.calls[0]?.[0]).toBe(80 / 127);
    expect(output.gains[5]?.gain.linearRampToValueAtTime.mock.calls[0]?.[0]).toBe(112 / 127);
    const samples = buffer?.samples ?? new Float32Array(0);
    expect(samples.every(Number.isFinite)).toBe(true);
    expect(samples.some((sample) => sample < 0)).toBe(true);
    expect(samples.some((sample) => sample > 0)).toBe(true);
    const peak = (section: Float32Array) => section.reduce((max, value) => Math.max(max, Math.abs(value)), 0);
    expect(peak(samples.slice(-Math.floor(maxStroke / 8)))).toBeLessThan(peak(samples.slice(0, maxStroke / 8)) / 20);

    second?.onended?.();
    expect(second?.disconnect).toHaveBeenCalledOnce();
    expect(output.gains[5]?.disconnect).toHaveBeenCalledOnce();
    await reach(output, lead + maxStroke);
    expect(first?.disconnect).toHaveBeenCalledOnce();
    expect(output.gains[4]?.disconnect).toHaveBeenCalledOnce();
    expect(output.oscillators[0]?.disconnect).not.toHaveBeenCalled();

    await player.play("s1", "3", 1, false);
    expect(output.close).toHaveBeenCalledOnce();
    expect(output.oscillators[0]?.disconnect).toHaveBeenCalledOnce();
    expect(Output.latest().buffers[0]?.samples).toEqual(samples);
    player.stop();
    expect(Output.latest().strokes.every((stroke) => stroke.onended === null)).toBe(true);
    expect(Output.latest().strokes.every((stroke) => stroke.disconnect.mock.calls.length === 1)).toBe(true);
    expect(vi.getTimerCount()).toBe(0);
  },
);

test("plays pitched holds without allocating a noise buffer", async () => {
  const player = new Player(async (call) => oneBar(call, [onset(69, 24_000)]), vi.fn());
  await player.play("s1", "3", 1, false);
  const output = Output.latest();
  expect(output.buffers).toHaveLength(0);
  expect(output.strokes).toHaveLength(0);
  expect(output.oscillators[0]?.frequency.value).toBe(440);
  expect(output.oscillators[0]?.start).toHaveBeenCalledExactlyOnceWith(0.03);
  expect(output.oscillators[0]?.stop).toHaveBeenCalledExactlyOnceWith(0.53);
  player.stop();
});

test("clips a Dead stroke at loop entry and the exclusive edge and schedules another at wrap", async () => {
  const changed = vi.fn();
  const bars = [
    { number: 1, start: 0, end: 4800 },
    { number: 2, start: 4800, end: 9600 },
    { number: 3, start: 9600, end: 14_400 },
  ];
  const player = new Player(
    async (call) => ({
      ...integralPreview(call, bars, 1),
      endFrame: 14_400,
      holds: [
        { ...dead(64, 5000), start: 4700 },
        { ...dead(67, 10_200), start: 9550 },
      ],
      bars,
      cursor: [
        [
          ["0", 0, 0],
          ["4", 4800, 1],
        ],
        [
          ["0", 4800, 0],
          ["4", 9600, 1],
        ],
        [
          ["0", 9600, 0],
          ["4", 14_400, 1],
        ],
      ],
    }),
    changed,
  );
  await player.play("s1", "3", 2, true);
  const output = Output.latest();
  expect(output.strokes).toHaveLength(1);
  expect(output.strokes[0]?.start).toHaveBeenCalledExactlyOnceWith(1440 / 48_000);
  expect(output.strokes[0]?.stop).toHaveBeenCalledExactlyOnceWith(1640 / 48_000);
  await reach(output, 4320);
  const starts = [1440, 6190, 6240, 10_990, 11_040, 15_790, 15_840];
  const stops = [1640, 6240, 6440, 11_040, 11_240, 15_840, 16_040];
  expect(output.strokes.map((source) => source.start.mock.calls)).toEqual(starts.map((frame) => [[frame / 48_000]]));
  expect(output.strokes.map((source) => source.stop.mock.calls)).toEqual(stops.map((frame) => [[frame / 48_000]]));
  await reach(output, 6240);
  expect(output.strokes).toHaveLength(starts.length);
  expect(changed).toHaveBeenLastCalledWith({
    phase: "playing",
    message: null,
    bar: 2,
    progress: 0,
    cursor: {
      occurrence: 1,
      frame: 4800,
      timing: { rate: 48_000, endFrame: 14_400 },
      anchors: [
        ["0", 4800, 0],
        ["4", 9600, 1],
      ],
    },
  });
  expect(output.buffers).toHaveLength(1);
  expect(output.oscillators).toHaveLength(0);
  player.stop();
  expect(output.strokes.every((source) => source.disconnect.mock.calls.length === 1)).toBe(true);
  expect(output.close).toHaveBeenCalledOnce();
});

test.each([
  { rate: 44_100, plannedEnd: 5513, actualEnd: 2646, laterStart: 3675 },
  { rate: 48_000, plannedEnd: 6000, actualEnd: 2880, laterStart: 4000 },
])(
  "normalizes audible overlap and releases before attacks at $rate Hz",
  async ({ rate, plannedEnd, actualEnd, laterStart }) => {
    Output.rate = rate;
    const lead = Math.ceil(0.03 * rate);
    for (const [start, count] of [
      [actualEnd - 1, 2],
      [actualEnd, 1],
      [laterStart, 1],
    ] as const) {
      const player = new Player(
        async (call) => oneBar(call, [dead(64, plannedEnd), { ...onset(64, plannedEnd + 1200), start }]),
        vi.fn(),
      );
      await player.play("s1", "3", 1, false);
      const output = Output.latest();
      expect(output.gains[0]?.gain.value).toBeCloseTo(0.12 / Math.sqrt(count));
      await reach(output, Math.floor(0.02 * rate));
      expect(output.strokes[0]?.stop).toHaveBeenCalledExactlyOnceWith((lead + actualEnd) / rate);
      expect(output.oscillators[0]?.start).toHaveBeenCalledExactlyOnceWith((lead + start) / rate);
      player.stop();
    }
  },
);

test.each([false, true])("a slice at frame 4000 omits the expired Dead tail with loop=%s", async (loop) => {
  const bars = [
    { number: 1, start: 0, end: 4000 },
    { number: 2, start: 4000, end: 8000 },
  ];
  const player = new Player(
    async (call) => ({
      ...integralPreview(call, bars, 1),
      endFrame: 8000,
      bars,
      holds: [dead(64, call.practice ? 2880 : 6000), { ...onset(64, 7000), start: 4000 }],
    }),
    vi.fn(),
  );
  await player.play("s1", "3", 2, loop);
  const output = Output.latest();
  expect(output.gains[0]?.gain.value).toBeCloseTo(0.12);
  expect(output.oscillators[0]?.start).toHaveBeenCalledExactlyOnceWith(0.03);
  expect(output.strokes).toHaveLength(0);
  expect(output.buffers).toHaveLength(0);
  player.stop();
});

test("a straddling Dead stroke sounds only until its original audible end at entry and wrap", async () => {
  const bars = [
    { number: 1, start: 0, end: 2800 },
    { number: 2, start: 2800, end: 6400 },
  ];
  const player = new Player(
    async (call) => ({
      ...integralPreview(call, bars, 1),
      endFrame: 6400,
      bars,
      holds: [{ ...dead(64, 3080), start: 200 }],
    }),
    vi.fn(),
  );
  await player.play("s1", "3", 2, true);
  const output = Output.latest();
  expect(output.strokes).toHaveLength(1);
  expect(output.strokes[0]?.start).toHaveBeenCalledExactlyOnceWith(1440 / 48_000);
  expect(output.strokes[0]?.stop).toHaveBeenCalledExactlyOnceWith(1720 / 48_000);
  await reach(output, 1600);
  expect(output.strokes.map((source) => source.start.mock.calls)).toEqual(
    [1440, 5040, 8640, 12_240].map((frame) => [[frame / 48_000]]),
  );
  expect(output.strokes.map((source) => source.stop.mock.calls)).toEqual(
    [1720, 5320, 8920, 12_520].map((frame) => [[frame / 48_000]]),
  );
  expect(output.buffers).toHaveLength(1);
  expect(output.strokes.every(({ buffer }) => buffer === output.buffers[0])).toBe(true);
  player.stop();
  expect(output.strokes.every(({ disconnect }) => disconnect.mock.calls.length === 1)).toBe(true);
  expect(output.close).toHaveBeenCalledOnce();
});

test("the 64-voice limit counts a Dead stroke only while it can sound", async () => {
  const changed = vi.fn();
  const player = new Player(
    async (call) =>
      oneBar(call, [
        dead(64, 6000),
        ...Array.from({ length: 64 }, (_, key) => ({
          ...onset(key, 8000),
          start: call.revision === "3" ? 2800 : 4000,
        })),
      ]),
    changed,
  );
  await player.play("s1", "3", 1, false);
  expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "error" }));
  expect(Output.latest().gains).toHaveLength(0);

  await player.play("s1", "4", 1, false);
  const output = Output.latest();
  await reach(output, 960);
  expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing" }));
  expect(output.oscillators).toHaveLength(64);
  expect(output.strokes).toHaveLength(1);
  expect(output.gains[0]?.gain.value).toBeCloseTo(0.12 / 8);
  player.stop();
});

test("a Dead cap cannot hide a malformed raw interval beyond the timeline", async () => {
  const changed = vi.fn();
  const player = new Player(async (call) => oneBar(call, [dead(64, call.rate * 2 + 1)]), changed);
  await player.play("s1", "3", 1, false);
  expect(changed).toHaveBeenLastCalledWith(
    expect.objectContaining({
      phase: "error",
      message: "MIDI preview returned an invalid performance timeline.",
    }),
  );
  expect(Output.latest().gains).toHaveLength(0);
});

test.each([false, null, 1, "true", undefined])(
  "rejects a present Dead discriminator %j before creating a graph",
  async (malformed) => {
    const changed = vi.fn();
    const player = new Player(
      async (call) => oneBar(call, [{ ...onset(64, 3000), dead: malformed } as PreviewHold]),
      changed,
    );
    await player.play("s1", "3", 1, false);
    const output = Output.latest();
    expect(output.gains).toHaveLength(0);
    expect(output.buffers).toHaveLength(0);
    expect(output.close).toHaveBeenCalledOnce();
    expect(changed).toHaveBeenLastCalledWith({
      phase: "error",
      bar: null,
      progress: 0,
      message: "MIDI preview returned an invalid performance timeline.",
    });
  },
);

test("Stop cancels a deferred Dead timeline before it acquires a graph or buffer", async () => {
  let reply: ((preview: Preview) => void) | undefined;
  let call: PreviewCall | undefined;
  const changed = vi.fn();
  const prepare = vi.fn(
    (request: PreviewCall) =>
      new Promise<Preview>((resolve) => {
        call = request;
        reply = resolve;
      }),
  );
  const player = new Player(prepare, changed);
  const playing = player.play("s1", "3", 1, false);
  await vi.advanceTimersByTimeAsync(0);
  const output = Output.latest();
  expect(prepare).toHaveBeenCalledOnce();
  player.stop();
  if (!call || !reply) throw new Error("Preview did not request a timeline.");
  reply(oneBar(call, [dead(64, 3000)]));
  await playing;
  expect(output.gains).toHaveLength(0);
  expect(output.buffers).toHaveLength(0);
  expect(output.close).toHaveBeenCalledOnce();
  expect(changed).toHaveBeenLastCalledWith({ phase: "idle", bar: null, progress: 0, message: null });
});

test("a failed Dead envelope construction disconnects the allocated source and bus", async () => {
  Output.failOnEnvelope = true;
  const changed = vi.fn();
  const player = new Player(async (call) => oneBar(call, [dead(64, 3000)]), changed);
  await player.play("s1", "3", 1, false);
  const output = Output.latest();
  expect(output.strokes[0]?.start).not.toHaveBeenCalled();
  expect(output.strokes[0]?.stop).not.toHaveBeenCalled();
  expect(output.strokes[0]?.disconnect).toHaveBeenCalledOnce();
  expect(output.gains[0]?.disconnect).toHaveBeenCalledOnce();
  expect(output.close).toHaveBeenCalledOnce();
  expect(changed).toHaveBeenLastCalledWith(
    expect.objectContaining({ phase: "error", message: "Cannot create envelope." }),
  );
});

test("a failed release stops and disconnects both the partially scheduled and earlier voices", async () => {
  Output.failOnSecondStop = true;
  const changed = vi.fn();
  const player = new Player(async (call) => oneBar(call, [dead(64, 3000), dead(67, 3000)]), changed);
  await player.play("s1", "3", 1, false);
  const output = Output.latest();
  expect(output.strokes).toHaveLength(2);
  for (const stroke of output.strokes) {
    expect(stroke.start).toHaveBeenCalledOnce();
    expect(stroke.stop).toHaveBeenLastCalledWith();
    expect(stroke.disconnect).toHaveBeenCalledOnce();
    expect(stroke.onended).toBeNull();
  }
  expect(output.gains.every((gain) => gain.disconnect.mock.calls.length === 1)).toBe(true);
  expect(output.close).toHaveBeenCalledOnce();
  expect(changed).toHaveBeenLastCalledWith(
    expect.objectContaining({ phase: "error", message: "Cannot schedule stroke release." }),
  );
});
