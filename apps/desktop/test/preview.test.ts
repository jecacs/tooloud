import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Player, type Preview, type PreviewCall } from "../src/playback/player.ts";
import { integralPreview } from "./preview-fixture.ts";

class FakeGain {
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

class FakeOscillator {
  type = "sine";
  readonly frequency = { value: 0 };
  onended: (() => void) | null = null;
  readonly connect = vi.fn();
  readonly disconnect = vi.fn();
  readonly start = vi.fn();
  readonly stop = vi.fn();
}

class FakeBufferSource {
  buffer: { length: number } | null = null;
  onended: (() => void) | null = null;
  readonly connect = vi.fn();
  readonly disconnect = vi.fn();
  readonly start = vi.fn();
  readonly stop = vi.fn();
}

class FakeContext {
  static opened: FakeContext[] = [];
  static rate = 48_000;
  static resumeWith: (() => Promise<void>) | undefined;

  readonly sampleRate = FakeContext.rate;
  readonly oscillators: FakeOscillator[] = [];
  readonly bufferSources: FakeBufferSource[] = [];
  readonly gains: FakeGain[] = [];
  readonly destination = {};
  readonly merger = { connect: vi.fn(), disconnect: vi.fn() };
  state = "suspended";
  currentTime = 0;
  outputLatency: number | undefined;
  onstatechange: (() => void) | null = null;

  constructor() {
    FakeContext.opened.push(this);
  }

  readonly resume = vi.fn(async () => {
    await FakeContext.resumeWith?.();
    if (this.state !== "closed") this.state = "running";
  });

  readonly close = vi.fn(async () => {
    this.state = "closed";
  });

  createChannelMerger() {
    return this.merger;
  }

  createGain(): FakeGain {
    const gain = new FakeGain();
    this.gains.push(gain);
    return gain;
  }

  createOscillator(): FakeOscillator {
    const oscillator = new FakeOscillator();
    this.oscillators.push(oscillator);
    return oscillator;
  }

  createBuffer(_channels: number, length: number) {
    const data = new Float32Array(length);
    return { length, getChannelData: () => data };
  }

  createBufferSource() {
    const source = new FakeBufferSource();
    this.bufferSources.push(source);
    return source;
  }
}

function guitar(call: PreviewCall, key = 64): Preview {
  const bars = [{ number: 1, start: 0, end: call.rate * 2 }];
  return {
    ...integralPreview(call, bars, 1),
    endFrame: call.rate * 2,
    holds: [{ part: "guitar", key, velocity: 80, start: 0, end: call.rate / 2 }],
    bars,
  };
}

function chord(call: PreviewCall): Preview {
  const preview = guitar(call);
  return { ...preview, holds: [...preview.holds, ...guitar(call, 67).holds] };
}

/** Move the output clock while the chosen voice is connecting its envelope. */
function slipWhileConnecting(output: FakeContext, voice: number, time: number): void {
  const createGain = output.createGain.bind(output);
  vi.spyOn(output, "createGain").mockImplementation(() => {
    const gain = createGain();
    if (output.oscillators.length === voice) {
      gain.connect.mockImplementation(() => {
        output.currentTime = time;
      });
    }
    return gain;
  });
}

function context(): FakeContext {
  const output = FakeContext.opened.at(-1);
  if (!output) throw new Error("Audio was never requested.");
  return output;
}

async function reach(output: FakeContext, frame: number): Promise<void> {
  output.currentTime = frame / output.sampleRate;
  await vi.advanceTimersByTimeAsync(20);
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (given: Error) => void;
  const promise = new Promise<T>((success, failure) => {
    resolve = success;
    reject = failure;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  FakeContext.opened = [];
  FakeContext.rate = 48_000;
  FakeContext.resumeWith = undefined;
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", FakeContext);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test.each([
  { rate: 48_000, key: 64, frequency: 329.6276, length: 24_000, end: 96_000 },
  { rate: 44_100, key: 66, frequency: 369.9944, length: 22_050, end: 88_200 },
])("schedules one MIDI $key voice at $rate Hz and follows the silent remainder", async (control) => {
  const { rate, key, frequency, length, end } = control;
  FakeContext.rate = rate;
  const prepare = vi.fn(async (call: PreviewCall) => guitar(call, key));
  const changed = vi.fn();
  const player = new Player(prepare, changed);
  expect(FakeContext.opened).toHaveLength(0);

  const playing = player.play("s1", "3", 1, false);
  const output = context();
  expect(output.resume).toHaveBeenCalledOnce();
  expect(prepare).not.toHaveBeenCalled();
  expect(changed).toHaveBeenLastCalledWith({ phase: "starting", bar: null, progress: 0, message: null });
  await playing;
  expect(prepare).toHaveBeenCalledExactlyOnceWith({ session: "s1", revision: "3", rate });
  expect(output.oscillators).toHaveLength(1);
  const oscillator = output.oscillators[0];
  const lead = Math.ceil(0.03 * rate);
  expect(oscillator?.frequency.value).toBeCloseTo(frequency, 3);
  expect(oscillator?.start).toHaveBeenCalledExactlyOnceWith(lead / rate);
  expect(oscillator?.stop).toHaveBeenCalledExactlyOnceWith((lead + length) / rate);

  await reach(output, lead + rate);
  expect(changed).toHaveBeenLastCalledWith({ phase: "playing", bar: 1, progress: 0.5, message: null });
  expect(oscillator?.disconnect).toHaveBeenCalledOnce();
  expect(output.oscillators).toHaveLength(1);
  await reach(output, lead + end - 1);
  expect(changed).toHaveBeenLastCalledWith({ phase: "playing", bar: 1, progress: (end - 1) / end, message: null });
  await reach(output, lead + end);
  expect(changed).toHaveBeenLastCalledWith({ phase: "idle", bar: null, progress: 0, message: null });
  expect(output.close).toHaveBeenCalledOnce();
  expect(output.gains[0]?.disconnect).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);
});

const finalHold = (call: PreviewCall): Preview => {
  const preview = guitar(call);
  return { ...preview, holds: preview.holds.map((note) => ({ ...note, end: preview.endFrame })) };
};

test.each([
  { latency: 0.18, delay: 180 },
  { latency: 0.25, delay: 250 },
  { latency: 2, delay: 250 },
  { latency: Number.MAX_VALUE, delay: 250 },
  { latency: Number.NaN, delay: 0 },
  { latency: Number.POSITIVE_INFINITY, delay: 0 },
  { latency: -1, delay: 0 },
  { latency: 0, delay: 0 },
  { latency: undefined, delay: 0 },
])("naturally closes after $delay ms for reported output latency $latency", async ({ latency, delay }) => {
  const changed = vi.fn();
  const player = new Player(async (call) => finalHold(call), changed);
  try {
    await player.play("s", "1", 1, false);
    const output = context();
    output.outputLatency = latency;
    expect(output.oscillators[0]?.stop).toHaveBeenCalledExactlyOnceWith(2.03);
    await reach(output, 97_439);
    expect(output.close).not.toHaveBeenCalled();
    await reach(output, 97_440);
    if (delay > 0) {
      const stateCount = changed.mock.calls.length;
      await vi.advanceTimersByTimeAsync(delay - 1);
      expect(output.close).not.toHaveBeenCalled();
      expect(changed).toHaveBeenCalledTimes(stateCount);
      expect(output.oscillators).toHaveLength(1);
      await vi.advanceTimersByTimeAsync(1);
    }
    expect(output.close).toHaveBeenCalledOnce();
    expect(changed).toHaveBeenLastCalledWith({ phase: "idle", bar: null, progress: 0, message: null });
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    player.dispose();
  }
});

test.each(["stop", "replace", "dispose", "interrupt"] as const)(
  "releases a draining context immediately on %s",
  async (action) => {
    const changed = vi.fn();
    const player = new Player(async (call) => finalHold(call), changed);
    const timers = vi.spyOn(globalThis, "setTimeout");
    try {
      await player.play("old", "1", 1, false);
      const output = context();
      output.outputLatency = 0.18;
      await reach(output, 97_440);
      expect(output.close).not.toHaveBeenCalled();
      const queuedClose = timers.mock.calls.find(([, delay]) => delay === 180)?.[0];
      if (typeof queuedClose !== "function") throw new Error("Missing natural drain timer.");
      if (action === "replace") await player.play("new", "2", 1, true);
      else if (action === "stop") player.stop();
      else if (action === "dispose") player.dispose();
      else {
        output.state = "suspended";
        output.onstatechange?.();
        expect(changed).toHaveBeenLastCalledWith(
          expect.objectContaining({ phase: "error", message: "Audio output was interrupted." }),
        );
      }
      expect(output.close).toHaveBeenCalledOnce();
      queuedClose();
      await vi.advanceTimersByTimeAsync(250);
      expect(output.close).toHaveBeenCalledOnce();
      if (action === "replace") {
        expect(context()).not.toBe(output);
        expect(context().close).not.toHaveBeenCalled();
      } else {
        expect(vi.getTimerCount()).toBe(0);
      }
    } finally {
      timers.mockRestore();
      player.dispose();
    }
  },
);

test("a one-shot drains independently after replacing a live loop", async () => {
  const changed = vi.fn();
  const player = new Player(async (call) => finalHold(call), changed);
  try {
    await player.play("old", "1", 1, true);
    const loop = context();
    loop.outputLatency = 2;
    expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing" }));
    expect(loop.close).not.toHaveBeenCalled();
    expect(loop.oscillators[0]?.start).toHaveBeenCalledExactlyOnceWith(0.03);
    await player.play("new", "2", 1, false);
    const shot = context();
    expect(shot).not.toBe(loop);
    expect(loop.close).toHaveBeenCalledOnce();
    expect(loop.gains[0]?.disconnect).toHaveBeenCalledOnce();
    expect(shot.oscillators[0]?.stop).toHaveBeenCalledExactlyOnceWith(2.03);
    shot.outputLatency = 0.25;
    await reach(shot, 97_440);
    await vi.advanceTimersByTimeAsync(249);
    expect(shot.close).not.toHaveBeenCalled();
    expect(changed.mock.calls.filter(([state]) => state.phase === "idle")).toEqual([]);
    await vi.advanceTimersByTimeAsync(1);
    expect(shot.close).toHaveBeenCalledOnce();
    expect(loop.close).toHaveBeenCalledOnce();
    expect(changed.mock.calls.filter(([state]) => state.phase === "idle")).toEqual([
      [{ phase: "idle", bar: null, progress: 0, message: null }],
    ]);
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    player.dispose();
  }
});

function form(call: PreviewCall): Preview {
  const bars = [
    { number: 1, start: 0, end: 4800 },
    { number: 2, start: 4800, end: 9600 },
    { number: 3, start: 9600, end: 14_400 },
    { number: 2, start: 14_400, end: 19_200 },
  ];
  return {
    ...integralPreview(call, bars, 2),
    endFrame: 19_200,
    bars,
    holds: [
      { part: "guitar", key: 60, velocity: 80, start: 0, end: 4800 },
      { part: "guitar", key: 64, velocity: 80, start: 2400, end: 12_000 },
      { part: "guitar", key: 66, velocity: 80, start: 9600, end: 14_400 },
      { part: "guitar", key: 72, velocity: 80, start: 14_400, end: 19_200 },
    ],
  };
}

test("restarts one overlapping hold at the first bar occurrence and cuts it on each loop boundary", async () => {
  const changed = vi.fn();
  const player = new Player(async (call) => form(call), changed);
  await player.play("s1", "0", 2, true);
  const output = context();
  expect(output.oscillators.map((note) => note.start.mock.calls)).toEqual([[[0.03]]]);
  expect(output.oscillators.map((note) => note.stop.mock.calls)).toEqual([[[0.13]]]);
  await reach(output, 4320);
  expect(changed).toHaveBeenLastCalledWith({
    phase: "playing",
    bar: 2,
    progress: 0.6,
    message: null,
    time: { frame: 7680, rate: 48_000, endFrame: 19_200 },
  });
  expect(output.oscillators.map((note) => note.start.mock.calls)).toEqual([[[0.03]], [[0.13]], [[0.23]], [[0.33]]]);
  expect(output.oscillators.map((note) => note.stop.mock.calls)).toEqual([[[0.13]], [[0.23]], [[0.33]], [[0.43]]]);
  expect(output.oscillators[0]?.frequency.value).toBe(output.oscillators[1]?.frequency.value);
  const closed = output.onstatechange;
  player.stop();
  expect(output.close).toHaveBeenCalledOnce();
  expect(output.oscillators.every((note) => note.disconnect.mock.calls.length === 1)).toBe(true);
  closed?.();
  expect(changed).toHaveBeenLastCalledWith({ phase: "idle", bar: null, progress: 0, message: null });
  expect(vi.getTimerCount()).toBe(0);
});

test("plays subsequent occurrences and switches bars exactly at the exclusive frame", async () => {
  const changed = vi.fn();
  const player = new Player(async (call) => form(call), changed);
  await player.play("s1", "0", 2, false);
  const output = context();
  await reach(output, 4320);
  await reach(output, 6239);
  expect(changed).toHaveBeenLastCalledWith({ phase: "playing", bar: 2, progress: 4799 / 4800, message: null });
  await reach(output, 6240);
  expect(changed).toHaveBeenLastCalledWith({ phase: "playing", bar: 3, progress: 0, message: null });
  await reach(output, 9120);
  await reach(output, 11_040);
  expect(changed).toHaveBeenLastCalledWith({ phase: "playing", bar: 2, progress: 0, message: null });
  await reach(output, 15_840);
  expect(changed).toHaveBeenLastCalledWith({ phase: "idle", bar: null, progress: 0, message: null });
  expect(output.oscillators.map((note) => note.start.mock.calls)).toEqual([[[0.03]], [[0.13]], [[0.23]]]);
  expect(output.oscillators.map((note) => note.stop.mock.calls)).toEqual([[[0.18]], [[0.23]], [[0.33]]]);
});

test("refuses a silent loop and follows that same rest in non-looping Play", async () => {
  const changed = vi.fn();
  const example = (call: PreviewCall) => {
    const preview = form(call);
    return { ...preview, holds: preview.holds.filter((note) => note.key === 60) };
  };
  const player = new Player(async (call) => example(call), changed);
  await player.play("s1", "0", 3, true);
  expect(changed).toHaveBeenLastCalledWith({ ...problem, message: "This bar has no sounding notes to loop." });
  expect(context().oscillators).toHaveLength(0);
  expect(context().close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);

  await player.play("s1", "0", 3, false);
  const output = context();
  await reach(output, 2400);
  expect(changed).toHaveBeenLastCalledWith({ phase: "playing", bar: 3, progress: 0.2, message: null });
  expect(output.oscillators).toHaveLength(0);
  player.dispose();
  expect(output.close).toHaveBeenCalledOnce();
  await player.play("s1", "0", 1, false);
  expect(FakeContext.opened).toHaveLength(2);
  expect(vi.getTimerCount()).toBe(0);
});

test("Stop cancels pending resume without contacting the session", async () => {
  const resume = deferred<void>();
  FakeContext.resumeWith = () => resume.promise;
  const prepare = vi.fn(async (call: PreviewCall) => guitar(call));
  const changed = vi.fn();
  const player = new Player(prepare, changed);

  const first = player.play("s1", "0", 1, false);
  const retired = context();
  player.stop();
  await first;
  expect(retired.close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);

  resume.reject(new Error("Late audio refusal"));
  await vi.advanceTimersByTimeAsync(20);
  expect(prepare).not.toHaveBeenCalled();
  expect(retired.oscillators).toHaveLength(0);
  expect(changed).toHaveBeenLastCalledWith({ phase: "idle", bar: null, progress: 0, message: null });
});

test("disposal cancels pending preparation without waiting for the session", async () => {
  const prepared = deferred<Preview>();
  const prepare = vi.fn(() => prepared.promise);
  const changed = vi.fn();
  const player = new Player(prepare, changed);
  const first = player.play("s1", "0", 1, false);
  await vi.advanceTimersByTimeAsync(0);
  const retired = context();
  expect(prepare).toHaveBeenCalledOnce();
  player.dispose();
  await first;
  expect(retired.close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);

  prepared.resolve(guitar({ session: "s1", revision: "0", rate: 48_000 }));
  await vi.advanceTimersByTimeAsync(20);
  expect(retired.oscillators).toHaveLength(0);
  expect(changed).toHaveBeenCalledOnce();
});

test("repeated Play cancels the previous pending answer and the next playing graph", async () => {
  const first = deferred<Preview>();
  const changed = vi.fn();
  const player = new Player((call) => (call.revision === "0" ? first.promise : Promise.resolve(guitar(call))), changed);
  const pending = player.play("s1", "0", 1, false);
  const retired = context();
  await vi.advanceTimersByTimeAsync(0);
  await player.play("s2", "1", 1, true);
  await pending;
  const playing = context();
  first.reject(new Error("Stale session"));
  await vi.advanceTimersByTimeAsync(20);
  expect(retired.close).toHaveBeenCalledOnce();
  expect(retired.oscillators).toHaveLength(0);
  expect(playing.oscillators).toHaveLength(1);
  expect(changed).toHaveBeenLastCalledWith({ phase: "playing", bar: 1, progress: 0, message: null });
  await player.play("s2", "1", 1, false);
  expect(playing.oscillators[0]?.disconnect).toHaveBeenCalledOnce();
  expect(playing.close).toHaveBeenCalledOnce();
  expect(FakeContext.opened).toHaveLength(3);
  player.stop();
});

test("reports a refused output, a stalled start, and a later interruption", async () => {
  const changed = vi.fn();
  const player = new Player(async (call) => guitar(call), changed);
  FakeContext.resumeWith = async () => Promise.reject(new Error("Output is busy"));
  await player.play("s1", "0", 1, false);
  expect(changed).toHaveBeenLastCalledWith({ ...problem, message: "Output is busy" });
  expect(context().close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);

  FakeContext.resumeWith = () => deferred<void>().promise;
  const blocked = player.play("s1", "0", 1, false);
  await vi.advanceTimersByTimeAsync(5000);
  await blocked;
  expect(changed).toHaveBeenLastCalledWith({ ...problem, message: "Audio preview did not start in time." });
  expect(context().close).toHaveBeenCalledOnce();

  FakeContext.resumeWith = undefined;
  await player.play("s1", "0", 1, false);
  const output = context();
  output.state = "suspended";
  output.onstatechange?.();
  expect(changed).toHaveBeenLastCalledWith({ ...problem, message: "Audio output was interrupted." });
  expect(output.close).toHaveBeenCalledOnce();
  expect(output.oscillators[0]?.stop).toHaveBeenCalledTimes(2);
  expect(vi.getTimerCount()).toBe(0);
});

test("reports unavailable audio, Rust refusal and obsolete plans", async () => {
  const changed = vi.fn();
  const prepare = vi.fn(async (call: PreviewCall) => guitar(call));
  const player = new Player(prepare, changed);
  vi.stubGlobal("AudioContext", undefined);
  await player.play("s1", "0", 1, false);
  expect(changed).toHaveBeenLastCalledWith({ ...problem, message: "Audio output is unavailable." });
  expect(prepare).not.toHaveBeenCalled();

  vi.stubGlobal("AudioContext", FakeContext);
  prepare.mockRejectedValueOnce({ reason: "previewEmpty", message: "There are no sounding notes to preview." });
  await player.play("s1", "0", 1, false);
  expect(changed).toHaveBeenLastCalledWith({ ...problem, message: "There are no sounding notes to preview." });
  expect(context().close).toHaveBeenCalledOnce();

  prepare.mockResolvedValueOnce(guitar({ session: "s0", revision: "0", rate: 48_000 }));
  await player.play("s1", "0", 1, false);
  expect(changed).toHaveBeenLastCalledWith({
    ...problem,
    message: "MIDI preview does not match the requested score or output rate.",
  });
  expect(context().oscillators).toHaveLength(0);
  expect(context().close).toHaveBeenCalledOnce();
});

test("bounds queued voices and reports an underrun without skipping unscheduled attacks", async () => {
  const changed = vi.fn();
  const player = new Player(
    async (call) => ({
      ...guitar(call),
      holds: Array.from({ length: 300 }, (_, i) => ({ part: "guitar", key: 64, velocity: 80, start: i, end: i + 2 })),
    }),
    changed,
  );
  await player.play("s1", "0", 1, false);
  const output = context();
  expect(output.oscillators).toHaveLength(256);
  await reach(output, 1800);
  expect(changed).toHaveBeenLastCalledWith({ ...problem, message: "MIDI preview could not schedule audio in time." });
  expect(output.oscillators).toHaveLength(256);
  expect(output.oscillators.every((note) => note.disconnect.mock.calls.length === 1)).toBe(true);
  expect(output.close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);
});

test.each([
  { rate: 44_100, lead: 1323, firstEdge: 4410, refill: 441, refillEdge: 11_466 },
  { rate: 48_000, lead: 1440, firstEdge: 4800, refill: 480, refillEdge: 12_480 },
])(
  "separates the exact startup and attached scheduling edges at $rate Hz",
  async ({ rate, lead, firstEdge, refill, refillEdge }) => {
    FakeContext.rate = rate;
    const starts = [lead, firstEdge - 1, firstEdge, refillEdge - 1, refillEdge];
    const player = new Player(
      async (call) => ({
        ...guitar(call),
        holds: starts.map((frame) => ({
          part: "guitar",
          key: 64,
          velocity: 80,
          start: frame - lead,
          end: frame - lead + 1200,
        })),
      }),
      vi.fn(),
    );
    try {
      await player.play("edges", "1", 1, false);
      const output = context();
      const queued = () => output.oscillators.map(({ start }) => start.mock.calls);
      expect(queued()).toEqual(starts.slice(0, 2).map((frame) => [[frame / rate]]));
      await reach(output, refill);
      expect(queued()).toEqual(starts.slice(0, -1).map((frame) => [[frame / rate]]));
      await reach(output, refill + 1);
      expect(queued()).toEqual(starts.map((frame) => [[frame / rate]]));
      expect(output.oscillators.map(({ stop }) => stop.mock.calls)).toEqual(
        starts.map((frame) => [[(frame + 1200) / rate]]),
      );
      expect(output.close).not.toHaveBeenCalled();
    } finally {
      player.dispose();
    }
    expect(context().close).toHaveBeenCalledOnce();
  },
);

// Output-clock polls before the observed Bar 17 refill gap on the two-note eighth grid.
const barTurnRefills = [
  6192, 7402, 8448, 9773, 10_795, 12_187, 13_219, 14_189, 15_370, 16_339, 17_323, 18_538, 19_512, 20_515, 21_888,
  22_877, 24_154, 25_128, 26_117, 27_408, 28_435, 29_784, 30_811, 31_781, 33_110, 34_632, 35_602, 37_061, 38_045,
  39_514, 40_502, 41_798, 42_802, 44_165, 45_158, 46_579, 47_563, 48_960, 49_954, 51_379, 52_363, 53_342, 54_653,
  55_819, 57_158, 58_171, 59_448, 60_422, 61_776, 62_746, 63_725, 64_978, 66_130, 67_488, 69_125, 70_613, 71_938,
  73_454, 74_770, 76_368, 77_784, 78_811, 80_232, 81_202, 82_656, 83_674, 85_056, 86_045, 87_398, 88_392, 89_822,
  90_850, 92_256, 93_221, 94_608, 95_698, 97_032, 98_299, 99_994, 102_398, 106_747,
] as const;

function denseBarTurn({ session, revision, rate }: PreviewCall): Preview {
  const barFrames = 96_000;
  const eighthFrames = 12_000;
  const melody = [67, 69, 64, 71];
  const bars = Array.from({ length: 3 }, (_, index) => ({
    number: 16 + index,
    start: index * barFrames,
    end: (index + 1) * barFrames,
  }));
  const holds = bars.flatMap(({ number, start }) =>
    Array.from({ length: 8 }, (_, beat) => {
      const attack = start + beat * eighthFrames;
      const key = melody[(number + 3 * beat) % melody.length] ?? 67;
      return [key, 62].map((key) => ({
        part: "guitar",
        key,
        velocity: 80,
        start: attack,
        end: attack + eighthFrames,
      }));
    }).flat(),
  );
  return { session, revision, rate, endFrame: 3 * barFrames, bars, holds };
}

test.each([
  { refill: 116_885, late: false },
  { refill: 124_873, late: true },
])("preserves the captured Bar 17 attack before refill $refill", async ({ refill, late }) => {
  const rate = 48_000;
  const chordFrame = 112_872;
  const nextFrame = 124_872;
  const changed = vi.fn();
  const player = new Player(async (call) => denseBarTurn(call), changed);
  try {
    const playing = player.play("turn", "1", 16, false);
    const output = context();
    output.currentTime = 3432 / rate;
    await playing;
    expect(output.oscillators.map(({ start }) => start.mock.calls)).toEqual([[[4872 / rate]], [[4872 / rate]]]);
    for (const frame of barTurnRefills) await reach(output, frame);
    const chord = output.oscillators.filter(({ start }) => start.mock.calls[0]?.[0] === chordFrame / rate);
    expect(chord.map(({ frequency }) => Math.round(69 + 12 * Math.log2(frequency.value / 440)))).toEqual([67, 62]);
    expect(chord.map(({ stop }) => stop.mock.calls)).toEqual([[[nextFrame / rate]], [[nextFrame / rate]]]);
    const before = output.oscillators.length;
    const starts = () => output.oscillators.flatMap(({ start }) => start.mock.calls.map(([when]) => when));
    expect(starts()).not.toContain(nextFrame / rate);
    await reach(output, refill);
    if (late) {
      expect(changed).toHaveBeenLastCalledWith({
        ...problem,
        message: "MIDI preview could not schedule audio in time.",
      });
      expect(output.oscillators).toHaveLength(before);
      expect(starts()).not.toContain(nextFrame / rate);
      expect(output.close).toHaveBeenCalledOnce();
    } else {
      expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing", bar: 17 }));
      expect(starts().slice(before)).toEqual([nextFrame / rate, nextFrame / rate]);
      expect(chord.every(({ start }) => start.mock.calls.length === 1)).toBe(true);
      expect(output.close).not.toHaveBeenCalled();
      player.stop();
    }
    expect(output.oscillators.every(({ disconnect }) => disconnect.mock.calls.length === 1)).toBe(true);
    expect(output.close).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    player.dispose();
  }
});

test("refuses a first unqueued click and note together after the attached horizon misses their edge", async () => {
  const changed = vi.fn();
  const player = new Player(async (call) => {
    const preview = guitar(call);
    if (!preview.practice) throw new Error("Missing practice request.");
    return {
      ...preview,
      holds: [
        { part: "guitar", key: 64, velocity: 80, start: 0, end: 24_000 },
        { part: "guitar", key: 67, velocity: 80, start: 24_000, end: 48_000 },
      ],
      practice: { ...preview.practice, beats: [[0, 24_000, 48_000, 72_000]] },
    };
  }, changed);
  try {
    await player.play("click", "1", 1, false, 100, "metronome");
    const output = context();
    expect(output.bufferSources.map(({ start }) => start.mock.calls)).toEqual([[[0.03]]]);
    expect(output.oscillators.map(({ start }) => start.mock.calls)).toEqual([[[0.03]]]);
    await reach(output, 13_440);
    expect(output.bufferSources).toHaveLength(1);
    expect(output.oscillators).toHaveLength(1);
    await reach(output, 25_441);
    expect(changed).toHaveBeenLastCalledWith({
      ...problem,
      message: "MIDI preview could not schedule audio in time.",
    });
    expect(output.bufferSources).toHaveLength(1);
    expect(output.oscillators).toHaveLength(1);
    expect(output.bufferSources[0]?.disconnect).toHaveBeenCalledOnce();
    expect(output.oscillators[0]?.disconnect).toHaveBeenCalledOnce();
    expect(output.close).toHaveBeenCalledOnce();
  } finally {
    player.dispose();
  }
});

test.each([0, 0.001, 0.03])("keeps chord attacks simultaneous when setup reaches %s seconds", async (time) => {
  const changed = vi.fn();
  const player = new Player(async (call) => chord(call), changed);
  const playing = player.play("s1", "0", 1, false);
  const output = context();
  slipWhileConnecting(output, 2, time);
  await playing;
  expect(output.oscillators.map((note) => note.start.mock.calls)).toEqual([[[0.03]], [[0.03]]]);
  expect(changed).toHaveBeenLastCalledWith({ phase: "playing", bar: 1, progress: 0, message: null });
  player.dispose();
  expect(output.close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);
});

test.each([
  { voice: 1, time: 0.041 },
  { voice: 2, time: 0.041 },
  { voice: 2, time: 0.09 },
  { voice: 2, time: 0.03 + 0.25 / 48_000 },
])("fails and detaches the chord if voice $voice finishes setup late at $time seconds", async ({ voice, time }) => {
  const changed = vi.fn();
  const player = new Player(async (call) => chord(call), changed);
  const playing = player.play("s1", "0", 1, false);
  const output = context();
  slipWhileConnecting(output, voice, time);
  await playing;

  expect(changed).toHaveBeenLastCalledWith({ ...problem, message: "MIDI preview could not schedule audio in time." });
  expect(output.oscillators).toHaveLength(voice);
  expect(output.oscillators[voice - 1]?.start).not.toHaveBeenCalled();
  expect(output.oscillators[voice - 1]?.stop).not.toHaveBeenCalled();
  if (voice === 2) {
    expect(output.oscillators[0]?.start).toHaveBeenCalledExactlyOnceWith(0.03);
    expect(output.oscillators[0]?.stop.mock.calls).toEqual([[0.53], []]);
  }
  for (const oscillator of output.oscillators) {
    expect(oscillator.disconnect).toHaveBeenCalledOnce();
    expect(oscillator.onended).toBeNull();
  }
  for (const gain of output.gains) expect(gain.disconnect).toHaveBeenCalledOnce();
  expect(output.close).toHaveBeenCalledOnce();
  expect(output.onstatechange).toBeNull();
  expect(vi.getTimerCount()).toBe(0);
});

test.each([
  { cut: "source hold", start: 0, end: 1, bar: 1, loop: false },
  { cut: "hold after a jump", start: 0, end: 4801, bar: 2, loop: false },
  { cut: "hold before the loop end", start: 4799, end: 6000, bar: 1, loop: true },
])("refuses a one-frame $cut before creating the graph", async ({ start, end, bar, loop }) => {
  const changed = vi.fn();
  const player = new Player(
    async (call) => ({
      ...form(call),
      holds: [{ part: "guitar", key: 64, velocity: 80, start, end }],
    }),
    changed,
  );
  await player.play("s1", "0", bar, loop);
  const output = context();
  expect(changed).toHaveBeenLastCalledWith({
    ...problem,
    message: "MIDI preview cannot play a note that lasts only one output frame.",
  });
  expect(output.oscillators).toHaveLength(0);
  expect(output.gains).toHaveLength(0);
  expect(output.close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);
});

test.each([3, 24_000])("schedules a note one frame after the beat exactly, with release at frame %s", async (end) => {
  const player = new Player(
    async (call) => ({
      ...guitar(call),
      holds: [{ part: "guitar", key: 64, velocity: 80, start: 1, end }],
    }),
    vi.fn(),
  );
  await player.play("s1", "0", 1, false);
  const output = context();
  expect(output.oscillators).toHaveLength(1);
  expect(output.oscillators[0]?.start).toHaveBeenCalledExactlyOnceWith(1441 / 48_000);
  expect(output.oscillators[0]?.stop).toHaveBeenCalledExactlyOnceWith((1440 + end) / 48_000);
  player.dispose();
});

const problem = { phase: "error", bar: null, progress: 0 };

function performedForm(call: PreviewCall): Preview {
  const { rate } = call;
  const meter = { beats: 4, unit: 4 };
  const endFrame = (23 * rate) / 3;
  const bars = [
    { number: 1, start: 0, end: 3 * rate },
    { number: 2, start: 3 * rate, end: 5 * rate },
    { number: 1, start: 5 * rate, end: endFrame },
  ];
  return {
    ...integralPreview(call, bars, 2),
    endFrame,
    bars,
    holds: [
      { part: "guitar", key: 64, velocity: 80, start: 0, end: rate / 2 },
      { part: "guitar", key: 64, velocity: 80, start: 3 * rate, end: (7 * rate) / 2 },
      { part: "second", key: 67, velocity: 90, start: 3 * rate, end: 4 * rate },
      { part: "guitar", key: 64, velocity: 80, start: 5 * rate, end: (17 * rate) / 3 },
    ],
    context: [
      {
        meter,
        cuts: [
          [0, "120"],
          [rate, "60"],
        ],
      },
      {
        meter: { beats: 3, unit: 4 },
        cuts: [
          [3 * rate, "90"],
          [4 * rate, "241/2"],
        ],
      },
      { meter, cuts: [[5 * rate, "241/2"]] },
    ],
  };
}

test.each([44_100, 48_000])("publishes exact cuts on the $rate Hz clock without a cursor", async (rate) => {
  FakeContext.rate = rate;
  const changed = vi.fn();
  const player = new Player(async (call) => performedForm(call), changed);
  const lead = (30 * rate) / 1000;
  await player.play("s1", "0", 1, false);
  const output = context();
  await reach(output, lead - 1);
  expect(changed).toHaveBeenLastCalledWith({ phase: "playing", bar: 1, progress: 0, message: null });
  for (const [frame, bar, beats, quarterTempo] of [
    [0, 1, 4, "120"],
    [rate - 1, 1, 4, "120"],
    [rate, 1, 4, "60"],
    [rate + 1, 1, 4, "60"],
    [3 * rate - 1, 1, 4, "60"],
    [3 * rate, 2, 3, "90"],
    [3 * rate + 1, 2, 3, "90"],
    [4 * rate - 1, 2, 3, "90"],
    [4 * rate, 2, 3, "241/2"],
    [4 * rate + 1, 2, 3, "241/2"],
    [5 * rate - 1, 2, 3, "241/2"],
    [5 * rate, 1, 4, "241/2"],
    [5 * rate + 1, 1, 4, "241/2"],
    [(23 * rate) / 3 - 1, 1, 4, "241/2"],
  ] as const) {
    await reach(output, lead + frame);
    expect(changed.mock.lastCall?.[0], `performance frame ${frame}`).toMatchObject({
      phase: "playing",
      bar,
      performed: { meter: { beats, unit: 4 }, quarterTempo },
    });
    expect(changed.mock.lastCall?.[0]).not.toHaveProperty("cursor");
  }
  await reach(output, lead + (23 * rate) / 3);
  expect(changed).toHaveBeenLastCalledWith({ phase: "idle", bar: null, progress: 0, message: null });
  expect(output.close).toHaveBeenCalledOnce();
});

function graph(output: FakeContext) {
  const nodes = [output.destination, output.merger, ...output.gains, ...output.oscillators];
  const routes = ({ connect }: FakeGain | FakeOscillator | FakeContext["merger"]) =>
    connect.mock.calls.map(([target, ...channels]) => [nodes.indexOf(target), ...channels]);
  return {
    merger: routes(output.merger),
    gains: output.gains.map((node) => ({ level: node.gain.value, routes: routes(node) })),
    notes: output.oscillators.map((note) => ({
      type: note.type,
      pitch: note.frequency.value,
      routes: routes(note),
      attacks: note.start.mock.calls,
      releases: note.stop.mock.calls,
    })),
  };
}

test.each([44_100, 48_000])("wraps bar 2 at $rate Hz with the same schedule and stereo routes", async (rate) => {
  FakeContext.rate = rate;
  const lead = (30 * rate) / 1000;
  const start = "90";
  const later = "241/2";
  const play = async (withContext: boolean) => {
    const changed = vi.fn();
    const player = new Player(async (call) => {
      const { context: performed, ...legacy } = performedForm(call);
      return withContext && performed ? { ...legacy, context: performed } : legacy;
    }, changed);
    player.setTrackMix(
      new Map([
        ["guitar", { muted: false, solo: false, pan: -50, volume: 100 }],
        ["second", { muted: false, solo: false, pan: 50, volume: 100 }],
      ]),
    );
    await player.play("s1", "0", 2, true);
    const output = context();
    const positions = [
      [-1, undefined],
      [0, start],
      [1, start],
      [rate - 1, start],
      [rate, later],
      [rate + 1, later],
      [2 * rate - 1, later],
      [2 * rate, start],
      [2 * rate + 1, start],
    ] as const;
    for (const [elapsed, quarterTempo] of positions) {
      await reach(output, lead + elapsed);
      const progress = (Math.max(0, elapsed) % (2 * rate)) / (2 * rate);
      expect(changed).toHaveBeenLastCalledWith({
        phase: "playing",
        bar: 2,
        progress,
        message: null,
        ...(withContext && quarterTempo ? { performed: { meter: { beats: 3, unit: 4 }, quarterTempo } } : {}),
        ...(elapsed >= 0
          ? { time: { frame: 3 * rate + (elapsed % (2 * rate)), rate, endFrame: (23 * rate) / 3 } }
          : {}),
      });
    }
    const sound = graph(output);
    player.stop();
    expect(output.close).toHaveBeenCalledOnce();
    return sound;
  };
  const sound = await play(true);
  expect(sound).toEqual(await play(false));
  expect(sound.notes.map(({ attacks, releases }) => [attacks[0], releases[0]])).toEqual([
    [[0.03], [0.53]],
    [[0.03], [1.03]],
    [[2.03], [2.53]],
    [[2.03], [3.03]],
  ]);
  expect(sound.gains.slice(1, 5)).toEqual([
    { level: 1, routes: [[1, 0, 0]] },
    { level: 0.5, routes: [[1, 0, 1]] },
    { level: 0.5, routes: [[1, 0, 0]] },
    { level: 1, routes: [[1, 0, 1]] },
  ]);
  expect(vi.getTimerCount()).toBe(0);
});

const fourths = { beats: 4, unit: 4 };
const malformedContexts: readonly (readonly [string, unknown])[] = [
  [
    "wrong length",
    [
      { meter: fourths, cuts: [[0, "120"]] },
      { meter: fourths, cuts: [[0, "120"]] },
    ],
  ],
  ["missing meter", [{ cuts: [[0, "120"]] }]],
  ["null occurrence", [null]],
  ["object in place of map", { meter: fourths, cuts: [[0, "120"]] }],
  ["missing first cut", [{ meter: fourths, cuts: [] }]],
  ["too many cuts", [{ meter: fourths, cuts: new Array(8193) }]],
  ["incorrect first frame", [{ meter: fourths, cuts: [[1, "120"]] }]],
  [
    "duplicate frames",
    [
      {
        meter: fourths,
        cuts: [
          [0, "120"],
          [0, "60"],
        ],
      },
    ],
  ],
  [
    "exclusive end",
    [
      {
        meter: fourths,
        cuts: [
          [0, "120"],
          [96_000, "60"],
        ],
      },
    ],
  ],
  [
    "noninteger frame",
    [
      {
        meter: fourths,
        cuts: [
          [0, "120"],
          [1.5, "60"],
        ],
      },
    ],
  ],
  ["extra tuple item", [{ meter: fourths, cuts: [[0, "120", 0]] }]],
  ["invalid beat count", [{ meter: { beats: 256, unit: 4 }, cuts: [[0, "120"]] }]],
  ["invalid meter unit", [{ meter: { beats: 4, unit: 3 }, cuts: [[0, "120"]] }]],
  ...[
    120,
    "",
    "0",
    "-120",
    "0120",
    "120.0",
    "120\n",
    "1e2",
    "120/01",
    "120/1",
    "240/2",
    "120/0",
    "9223372036854775808",
    "1/18446744073709551616",
    "1".repeat(41),
  ].map((value) => [JSON.stringify(value), [{ meter: fourths, cuts: [[0, value]] }]] as const),
] as const;

test.each(malformedContexts)("discards the optional map for %s and keeps the routed hold", async (_, supplied) => {
  const changed = vi.fn();
  const player = new Player(
    async (call) => ({
      ...guitar(call),
      context: supplied as NonNullable<Preview["context"]>,
    }),
    changed,
  );
  await player.play("s1", "0", 1, false);
  const output = context();
  await reach(output, 1440);
  expect(changed).toHaveBeenLastCalledWith({ phase: "playing", bar: 1, progress: 0, message: null });
  expect(output.oscillators).toHaveLength(1);
  expect(output.oscillators[0]?.start).toHaveBeenCalledExactlyOnceWith(0.03);
  player.stop();
});

test.each(["late cut", "total cut limit"])("keeps a legacy cursor with no context after %s", async (fault) => {
  const changed = vi.fn();
  const player = new Player(async (call) => {
    const preview = performedForm(call);
    const cursor = preview.bars.map(
      ({ start, end }) =>
        [
          ["0", start, 0],
          ["4", end, 1],
        ] as const,
    );
    const cuts = (from: number, count: number) =>
      Array.from({ length: count }, (_, index) => [from + index, "120"] as const);
    const map: NonNullable<Preview["context"]> =
      fault === "late cut"
        ? [
            { meter: fourths, cuts: [[0, "90"]] },
            { meter: fourths, cuts: [[3 * call.rate, "90"]] },
            {
              meter: fourths,
              cuts: [
                [5 * call.rate, "90"],
                [preview.endFrame, "60"],
              ],
            },
          ]
        : [
            { meter: fourths, cuts: cuts(0, 4096) },
            { meter: fourths, cuts: cuts(3 * call.rate, 4096) },
            { meter: fourths, cuts: cuts(5 * call.rate, 1) },
          ];
    return { ...preview, cursor, context: map };
  }, changed);
  await player.play("s1", "0", 1, false);
  await reach(context(), 1440);
  expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", cursor: { occurrence: 0, frame: 0 } });
  expect(changed.mock.lastCall?.[0]).not.toHaveProperty("performed");
  player.stop();
});

test("keeps a legacy cursor with no context and supports the full rational domain without a cursor", async () => {
  const changed = vi.fn();
  const wide = "9223372036854775807/18446744073709551615";
  const player = new Player(
    async (call) =>
      call.revision === "0"
        ? {
            ...guitar(call),
            cursor: [
              [
                ["0", 0, 0],
                ["4", 2 * call.rate, 1],
              ],
            ],
          }
        : { ...guitar(call), context: [{ meter: null, cuts: [[0, wide]] }] },
    changed,
  );

  await player.play("s1", "0", 1, false);
  await reach(context(), 1440);
  expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", cursor: { occurrence: 0, frame: 0 } });
  expect(changed.mock.lastCall?.[0]).not.toHaveProperty("performed");
  await player.play("s1", "1", 1, false);
  const output = context();
  await reach(output, 1440);
  expect(changed.mock.lastCall?.[0]).toMatchObject({
    phase: "playing",
    performed: { meter: null, quarterTempo: wide },
  });
  expect(changed.mock.lastCall?.[0]).not.toHaveProperty("cursor");
  output.state = "interrupted";
  output.onstatechange?.();
  expect(changed).toHaveBeenLastCalledWith({ ...problem, message: "Audio output was interrupted." });
  expect(output.close).toHaveBeenCalledOnce();
});

test.each([{ session: "stale" }, { revision: "stale" }, { rate: 44_100 }, { bars: [] }])(
  "rejects a stale or broken timeline even with valid display context: %j",
  async (fault) => {
    const changed = vi.fn();
    const player = new Player(async (call) => ({ ...performedForm(call), ...fault }), changed);
    await player.play("s1", "0", 1, false);
    expect(changed.mock.lastCall?.[0]).toMatchObject(problem);
    expect(changed.mock.lastCall?.[0]).not.toHaveProperty("performed");
    expect(context().gains).toHaveLength(0);
    expect(context().oscillators).toHaveLength(0);
    expect(context().close).toHaveBeenCalledOnce();
  },
);

test("Stop during preparation clears display data and ignores a late answer from the previous owner", async () => {
  const pending = deferred<Preview>();
  const prepare = vi.fn(async (call: PreviewCall) => performedForm(call));
  const changed = vi.fn();
  const player = new Player(prepare, changed);
  await player.play("s1", "0", 1, false);
  await reach(context(), 1440);
  expect(changed.mock.lastCall?.[0]).toHaveProperty("performed");

  prepare.mockReturnValueOnce(pending.promise);
  const starting = player.play("s1", "0", 1, false);
  await vi.advanceTimersByTimeAsync(0);
  expect(prepare).toHaveBeenCalledTimes(2);
  expect(changed).toHaveBeenLastCalledWith({ phase: "starting", bar: null, progress: 0, message: null });
  const retired = context();
  player.stop();
  await starting;
  expect(changed).toHaveBeenLastCalledWith({ phase: "idle", bar: null, progress: 0, message: null });

  await player.play("s2", "1", 2, true);
  pending.resolve(performedForm({ session: "s1", revision: "0", rate: 48_000 }));
  await reach(context(), 1440);
  expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", bar: 2, performed: { quarterTempo: "90" } });
  expect(retired.oscillators).toHaveLength(0);
  expect(retired.close).toHaveBeenCalledOnce();
  player.stop();
  expect(vi.getTimerCount()).toBe(0);
});
