import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Player, type Preview, type PreviewCall, type PreviewHold } from "../src/playback/player.ts";
import type { TrackMix } from "../src/playback/track-mix.ts";
import { transportFor } from "../src/playback/transport.ts";
import { integralPreview } from "./preview-fixture.ts";

const rate = 48_000;
const call = { session: "s1", revision: "4", rate };
const first = "s1p1";
const second = "s1p2";
const silent = "s1p3";
const neutral = { muted: false, solo: false, volume: 100, pan: 0 };
const opening = { part: first, key: 64, velocity: 127, start: 0, end: 4320 };
const harmony = { part: second, key: 64, velocity: 80, start: 0, end: 2400 };

function plan(call: PreviewCall, holds = [opening, harmony]): Preview {
  const bars = [{ number: 1, start: 0, end: 4800 }];
  return { ...integralPreview(call, bars, 2), endFrame: 4800, bars, holds };
}

function mix(
  one: Partial<typeof neutral> = {},
  two: Partial<typeof neutral> = {},
  rest: Partial<typeof neutral> = {},
): TrackMix {
  return new Map([
    [first, { ...neutral, ...one }],
    [second, { ...neutral, ...two }],
    [silent, { ...neutral, ...rest }],
  ]);
}

class Node {
  readonly connect = vi.fn<(target: object, output?: number, input?: number) => void>();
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

class Oscillator extends Node {
  readonly frequency = { value: 0 };
  readonly start = vi.fn<(at: number) => void>();
  readonly stop = vi.fn<(at?: number) => void>();
  onended: (() => void) | null = null;
}

class Output {
  static opened: Output[] = [];
  static failOnGainConnection: number | undefined;
  readonly sampleRate = rate;
  readonly destination = {};
  readonly gains: Gain[] = [];
  readonly voices: Oscillator[] = [];
  readonly mergers: Node[] = [];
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

  createGain(): Gain {
    const gain = new Gain();
    this.gains.push(gain);
    if (this.gains.length === Output.failOnGainConnection) {
      gain.connect.mockImplementation(() => {
        throw new Error("Cannot attach track gain.");
      });
    }
    return gain;
  }

  createChannelMerger(count: number): Node {
    expect(count).toBe(2);
    const merger = new Node();
    this.mergers.push(merger);
    return merger;
  }

  createOscillator(): Oscillator {
    const source = new Oscillator();
    this.voices.push(source);
    return source;
  }

  static latest(): Output {
    const output = Output.opened.at(-1);
    if (!output) throw new Error("Preview output was never opened.");
    return output;
  }
}

beforeEach(() => {
  Output.opened = [];
  Output.failOnGainConnection = undefined;
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", Output);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function assertReleased(output: Output) {
  for (const node of [...output.gains, ...output.mergers, ...output.voices]) {
    expect(node.disconnect).toHaveBeenCalledOnce();
  }
  for (const voice of output.voices) expect(voice.onended).toBeNull();
  expect(output.close).toHaveBeenCalledOnce();
  expect(output.onstatechange).toBeNull();
  expect(vi.getTimerCount()).toBe(0);
}

test("updates the pending mix, routes simultaneous unisons and keeps the same buses across a loop", async () => {
  let finish!: (value: Preview) => void;
  const prepare = vi
    .fn(async () => plan(call))
    .mockImplementationOnce(
      () =>
        new Promise<Preview>((resolve) => {
          finish = resolve;
        }),
    );
  const player = new Player(prepare, vi.fn());
  player.setTrackMix(mix({ solo: true }));
  expect(Output.opened).toHaveLength(0);
  const playing = player.play(call.session, call.revision, 1, true);
  await vi.advanceTimersByTimeAsync(0);
  const scoped = { ...call, practice: { percent: 100, startBar: 1, throughBar: 1 } } as const;
  expect(prepare).toHaveBeenCalledExactlyOnceWith(scoped);
  const output = Output.latest();
  expect(output.gains).toHaveLength(0);
  player.setTrackMix(mix({ muted: true }, { volume: 40, pan: 50 }));
  finish(plan(scoped));
  await playing;

  const [master, leftA, rightA, leftB, rightB, envelopeA, envelopeB] = output.gains;
  const [merger] = output.mergers;
  expect(output.gains.map(({ gain }) => gain.value)).toEqual([0.12 / Math.sqrt(2), 0, 0, 0.2, 0.4, 1, 1]);
  expect(master?.connect).toHaveBeenCalledExactlyOnceWith(output.destination);
  expect(merger?.connect).toHaveBeenCalledExactlyOnceWith(master);
  expect(leftA?.connect).toHaveBeenCalledExactlyOnceWith(merger, 0, 0);
  expect(rightA?.connect).toHaveBeenCalledExactlyOnceWith(merger, 0, 1);
  expect(leftB?.connect).toHaveBeenCalledExactlyOnceWith(merger, 0, 0);
  expect(rightB?.connect).toHaveBeenCalledExactlyOnceWith(merger, 0, 1);
  expect(envelopeA?.connect.mock.calls).toEqual([[leftA], [rightA]]);
  expect(envelopeB?.connect.mock.calls).toEqual([[leftB], [rightB]]);
  expect(output.voices[0]?.stop).toHaveBeenCalledExactlyOnceWith(0.12);
  expect(output.voices[1]?.stop).toHaveBeenCalledExactlyOnceWith(0.08);

  output.currentTime = 0.04;
  await vi.advanceTimersByTimeAsync(20);
  expect(output.gains).toHaveLength(11);
  expect(output.gains.slice(7).map(({ connect }) => connect.mock.calls)).toEqual([
    [[leftA], [rightA]],
    [[leftB], [rightB]],
    [[leftA], [rightA]],
    [[leftB], [rightB]],
  ]);
  expect(output.voices.map(({ start }) => start.mock.calls)).toEqual([
    [[0.03]],
    [[0.03]],
    [[0.13]],
    [[0.13]],
    [[0.23]],
    [[0.23]],
  ]);
  expect(output.voices.map(({ stop }) => stop.mock.calls)).toEqual([
    [[0.12]],
    [[0.08]],
    [[0.22]],
    [[0.18]],
    [[0.32]],
    [[0.28]],
  ]);

  player.setTrackMix(mix({ solo: true, pan: -100 }, { solo: true, muted: true }));
  expect(leftA?.gain.linearRampToValueAtTime).toHaveBeenLastCalledWith(1, 0.055);
  expect(rightA?.gain.linearRampToValueAtTime).not.toHaveBeenCalled();
  expect(rightB?.gain.linearRampToValueAtTime).toHaveBeenLastCalledWith(0, 0.055);
  output.currentTime = 0.0475;
  player.setTrackMix(mix({ volume: 20 }, { solo: true }, { solo: true }));
  expect(leftA?.gain.setValueAtTime.mock.lastCall?.[0]).toBeCloseTo(0.5);
  expect(leftA?.gain.linearRampToValueAtTime).toHaveBeenLastCalledWith(0, 0.0625);
  expect(rightB?.gain.setValueAtTime.mock.lastCall?.[0]).toBeCloseTo(0.2);
  expect(rightB?.gain.linearRampToValueAtTime).toHaveBeenLastCalledWith(1, 0.0625);
  expect(leftA?.gain.cancelScheduledValues.mock.calls).toEqual([[0], [0]]);
  expect(master?.gain.cancelScheduledValues).not.toHaveBeenCalled();

  player.stop();
  player.setTrackMix(mix({}, {}, { solo: true }));
  expect(leftA?.gain.cancelScheduledValues.mock.calls).toEqual([[0], [0]]);
  assertReleased(output);
  await player.play(call.session, call.revision, 1, false);
  const restarted = Output.latest();
  expect(restarted.gains.slice(1, 5).map(({ gain }) => gain.value)).toEqual([0, 0, 0, 0]);
  expect(restarted.voices).toHaveLength(2);
  restarted.currentTime = 0.13;
  await vi.advanceTimersByTimeAsync(20);
  assertReleased(restarted);
});

test("retires an interrupted output and leaves the next mix independent of the old graph", async () => {
  const changed = vi.fn();
  const player = new Player(async () => plan(call), changed);
  await player.play(call.session, call.revision, 1, false);
  const interrupted = Output.latest();
  const callback = interrupted.onstatechange;
  interrupted.state = "suspended";
  callback?.();
  expect(changed).toHaveBeenLastCalledWith(
    expect.objectContaining({ phase: "error", message: "Audio output was interrupted." }),
  );
  player.setTrackMix(mix({ pan: -100 }, { volume: 25, pan: 100 }));
  assertReleased(interrupted);
  expect(interrupted.gains.every(({ gain }) => gain.cancelScheduledValues.mock.calls.length === 0)).toBe(true);
  await player.play(call.session, call.revision, 1, false);
  const next = Output.latest();
  expect(next.gains.slice(1, 5).map(({ gain }) => gain.value)).toEqual([1, 0, 0, 0.25]);
  callback?.();
  expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing" }));
  player.dispose();
  assertReleased(next);
});

test("releases partially connected gains if part graph construction fails", async () => {
  Output.failOnGainConnection = 5;
  const changed = vi.fn();
  const player = new Player(async () => plan(call), changed);
  player.setTrackMix(mix());
  await player.play(call.session, call.revision, 1, false);
  const output = Output.latest();
  expect(output.gains).toHaveLength(5);
  expect(output.mergers).toHaveLength(1);
  expect(output.voices).toHaveLength(0);
  expect(changed).toHaveBeenLastCalledWith(
    expect.objectContaining({ phase: "error", message: "Cannot attach track gain." }),
  );
  assertReleased(output);
});

test.each([undefined, null, "", "bad part", 7, "x".repeat(65)])("rejects malformed track identity %j", (part) => {
  const output = new Output();
  const holds = [opening, { ...harmony, part } as unknown as PreviewHold];
  expect(() => transportFor(output as unknown as BaseAudioContext, plan(call, holds), 1, false)).toThrow(
    "invalid track route",
  );
  expect(output.gains).toHaveLength(0);
  expect(output.voices).toHaveLength(0);
});

test.each([
  { muted: 1 },
  { solo: "true" },
  { volume: -1 },
  { volume: 101 },
  { volume: 0.5 },
  { pan: -101 },
  { pan: Number.NaN },
  { pan: 0.5 },
])("rejects invalid mix values on a silent part %j", (settings) => {
  const output = new Output();
  const invalid = mix({}, {}, settings as Partial<typeof neutral>);
  expect(() => transportFor(output as unknown as BaseAudioContext, plan(call), 1, false, 1, invalid)).toThrow(
    "invalid track mix settings",
  );
  expect(output.gains).toHaveLength(0);
  expect(output.voices).toHaveLength(0);
});

test("rejects another session's hold and excessive sounding parts before allocating a graph", () => {
  const output = new Output();
  const context = output as unknown as BaseAudioContext;
  expect(() => transportFor(context, plan(call, [opening, { ...harmony, part: "s2p2" }]), 1, false, 1, mix())).toThrow(
    "track outside the current score",
  );
  const holds = Array.from({ length: 33 }, (_, i) => ({ ...opening, part: `s1p${i + 1}` }));
  expect(() => transportFor(context, plan(call, holds), 1, false)).toThrow("more than 32 sounding tracks");
  expect(output.gains).toHaveLength(0);
  expect(output.mergers).toHaveLength(0);

  const known = new Map(holds.map(({ part }) => [part, neutral]));
  const transport = transportFor(context, plan(call, holds.slice(0, 32)), 1, false, 1, known);
  expect(output.gains).toHaveLength(65);
  expect(output.mergers).toHaveLength(1);
  transport.dispose();
});
