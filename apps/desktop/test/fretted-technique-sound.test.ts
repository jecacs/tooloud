import { expect, test, vi } from "vitest";
import { Player, type Preview, type PreviewHold } from "../src/playback/player.ts";
import { previewScope } from "../src/playback/practice.ts";
import { transportFor } from "../src/playback/transport.ts";

const rate = 48_000;
const lead = 1440;
const harmonic = { part: "guitar", key: 83, velocity: 80, start: 0, end: 24_000, harmonic: true } as const;
const plain = { part: "guitar", key: 83, velocity: 80, start: 0, end: 24_000 } as const;
const at = (frame: number) => (lead + frame) / rate;

class Node {
  readonly connect = vi.fn();
  readonly disconnect = vi.fn();
}

class Param {
  value = 0;
  readonly cancelScheduledValues = vi.fn();
  readonly setValueAtTime = vi.fn();
  readonly linearRampToValueAtTime = vi.fn();
  readonly exponentialRampToValueAtTime = vi.fn();
}

class Oscillator extends Node {
  type = "triangle";
  onended: (() => void) | null = null;
  readonly start = vi.fn();
  readonly stop = vi.fn();
  readonly frequency = new Param();
}

class Output {
  static latest: Output;
  readonly sampleRate = rate;
  readonly destination = {};
  readonly mixer = new Node();
  readonly gains: (Node & { gain: Param })[] = [];
  readonly oscillators: Oscillator[] = [];
  currentTime = 0;
  state = "suspended";
  onstatechange: (() => void) | null = null;
  readonly resume = vi.fn(async () => {
    this.state = "running";
  });
  readonly close = vi.fn(async () => {
    this.state = "closed";
  });

  constructor() {
    Output.latest = this;
  }

  createChannelMerger() {
    return this.mixer;
  }

  createGain() {
    const gain = Object.assign(new Node(), { gain: new Param() });
    this.gains.push(gain);
    return gain;
  }

  createOscillator() {
    const oscillator = new Oscillator();
    this.oscillators.push(oscillator);
    return oscillator;
  }

  get context() {
    return this as unknown as BaseAudioContext;
  }
}

function preview(holds: readonly unknown[], ends = [96_000]): Preview {
  return {
    session: "score",
    revision: "1",
    rate,
    endFrame: Number(ends.at(-1)),
    bars: ends.map((end, index) => ({ number: index + 1, start: ends[index - 1] ?? 0, end })),
    holds: holds as readonly PreviewHold[],
  };
}

function refused(timeline: Preview, diagnostic: string, scope?: NonNullable<ReturnType<typeof previewScope>>) {
  const output = new Output();
  const beforeGraph = vi.fn();
  expect(() =>
    transportFor(
      output.context,
      timeline,
      scope?.startBar ?? 1,
      scope?.throughBar != null,
      1,
      undefined,
      scope,
      beforeGraph,
    ),
  ).toThrow(diagnostic);
  expect(beforeGraph).not.toHaveBeenCalled();
  expect(output.gains).toHaveLength(0);
  expect(output.oscillators).toHaveLength(0);
}

const invalidTimeline = "invalid performance timeline";
const invalidPractice = "invalid practice timing";

test.each([false, null, undefined, 1, "true", { key: 83 }])(
  "rejects %j as a harmonic flag before building the graph",
  (value) => {
    refused(preview([{ ...harmonic, harmonic: value }]), invalidTimeline);
  },
);

test("refuses an inherited flag and accessors without calling them", () => {
  const getter = vi.fn(() => true);
  refused(preview([Object.setPrototypeOf({ ...plain }, { harmonic: true })]), invalidTimeline);
  refused(preview([Object.defineProperty({ ...plain }, "harmonic", { get: getter })]), invalidTimeline);
  expect(getter).not.toHaveBeenCalled();
});

test.each([
  { key: -1 },
  { key: 128 },
  { key: 1.5 },
  { end: 1 },
  { end: 0 },
  { dead: true },
  { vibrato: "slight" },
  { tremoloBarVibrato: "wide" },
  {
    bend: [
      [0, 0],
      [100, 2],
    ],
  },
])("rejects a harmonic hold with %j", (change) => {
  refused(preview([{ ...harmonic, ...change }]), invalidTimeline);
});

test.each([0, 127])("plays the valid MIDI limit %i through a two-frame harmonic hold", (key) => {
  const output = new Output();
  const transport = transportFor(output.context, preview([{ ...harmonic, key, end: 2 }]), 1, false);
  try {
    transport.update();
    expect(output.oscillators[0]?.type).toBe("sine");
    expect(output.oscillators[0]?.start).toHaveBeenCalledExactlyOnceWith(at(0));
    expect(output.oscillators[0]?.stop).toHaveBeenCalledExactlyOnceWith(at(2));
  } finally {
    transport.dispose();
  }
});

test.each(["incoming", "outgoing"])("refuses a harmonic on the %s transition endpoint before clipping", (edge) => {
  const scope = previewScope(2, true, 100);
  if (!scope) throw new Error("Missing practice scope.");
  const source = {
    ...(edge === "outgoing" ? harmonic : plain),
    key: 71,
    end: 2000,
    transition: { kind: "legatoSlide", to: 1 },
  };
  const target = { ...(edge === "incoming" ? harmonic : plain), start: 2000, end: 3000 };
  refused(
    {
      ...preview([source, target, { ...plain, start: 5000 }], [5000, 96_000]),
      practice: { ...scope, first: 1, last: 1, peak: 1, mode: "integral" },
    },
    "invalid fretted transition",
    scope,
  );
});

test("refuses a harmonic flag in a preview, bar or practice timing record", () => {
  const base = preview([{ ...plain, end: 2000 }], [3600, 8000]);
  const scope = previewScope(1, true, 70);
  if (!scope) throw new Error("Missing practice scope.");
  const practice = {
    ...scope,
    mode: "fractional",
    first: 0,
    last: 0,
    peak: 1,
    phase: { whole: 3600, increment: 1, denominator: 3, bars: [0, 1], holds: [[0, 0]] },
  } as const;
  const timeline = { ...base, practice };
  refused(Object.assign({}, base, { harmonic: true }), invalidTimeline);
  refused({ ...base, bars: [{ number: 1, start: 0, end: 8000, ...{ harmonic: true } }] }, invalidTimeline);
  refused({ ...timeline, practice: { ...practice, ...{ harmonic: true } } }, invalidPractice, scope);
  refused(
    { ...timeline, practice: { ...practice, phase: { ...practice.phase, ...{ harmonic: true } } } },
    invalidPractice,
    scope,
  );
});

test("preserves separate harmonic and ordinary carriers through a clipped seek and fractional loop", () => {
  const base = preview(
    [
      { ...harmonic, start: 950, end: 5100 },
      { ...plain, start: 1200, end: 3000 },
    ],
    [1000, 4600, 8000],
  );
  const output = new Output();
  const scope = previewScope(2, true, 70);
  if (!scope) throw new Error("Missing practice scope.");
  const fractional: Preview = {
    ...base,
    practice: {
      ...scope,
      mode: "fractional",
      first: 1,
      last: 1,
      peak: 2,
      phase: {
        whole: 3600,
        increment: 1,
        denominator: 3,
        bars: [1, 2],
        holds: [
          [2, 0],
          [1, 1],
        ],
      },
    },
  };
  const looping = transportFor(output.context, fractional, 2, true, 1, undefined, scope);
  try {
    looping.update();
    for (const frame of [3300, 6900, 10_400]) {
      output.currentTime = at(frame);
      looping.update();
    }
    const tones = output.oscillators.filter(({ type }) => type === "sine");
    expect(tones.slice(0, 4).map(({ start, stop }) => [start.mock.calls[0]?.[0], stop.mock.calls[0]?.[0]])).toEqual([
      [at(0), at(3600)],
      [at(3600), at(7201)],
      [at(7201), at(10_801)],
      [at(10_801), at(14_401)],
    ]);
    const siblings = output.oscillators.filter(({ type }) => type === "triangle");
    expect(siblings.length).toBeGreaterThanOrEqual(4);
    expect(siblings[0]?.start).toHaveBeenCalledExactlyOnceWith(at(200));
    expect(siblings[0]?.stop).toHaveBeenCalledExactlyOnceWith(at(2000));
    expect(tones[0]?.frequency.value).toBeCloseTo(987.7666, 3);
    expect(siblings[0]?.frequency.value).toBe(tones[0]?.frequency.value);
  } finally {
    looping.dispose();
  }
  for (const source of output.oscillators) {
    expect(source.onended).toBeNull();
    expect(source.disconnect).toHaveBeenCalledOnce();
  }

  const seekOutput = new Output();
  const seek = transportFor(seekOutput.context, base, 2, false);
  try {
    seek.update();
    expect(seekOutput.oscillators[0]?.type).toBe("sine");
    expect(seekOutput.oscillators[0]?.start).toHaveBeenCalledExactlyOnceWith(at(0));
    expect(seekOutput.oscillators[0]?.stop).toHaveBeenCalledExactlyOnceWith(at(4100));
  } finally {
    seek.dispose();
  }
});

test("refuses a harmonic outside a compatibility loop and a later one-frame fractional slice", () => {
  const scope = previewScope(1, true, 100);
  if (!scope) throw new Error("Missing practice scope.");
  refused(
    {
      ...preview(
        [
          { ...plain, end: 4000 },
          { ...harmonic, start: 5000 },
        ],
        [5000, 96_000],
      ),
      practice: { ...scope, first: 0, last: 0, peak: 1, mode: "compatibility" },
    },
    invalidPractice,
    scope,
  );
  refused(
    {
      ...preview([{ ...harmonic, end: 2 }], [6000]),
      practice: {
        ...scope,
        first: 0,
        last: 0,
        peak: 1,
        mode: "fractional",
        phase: { whole: 6000, increment: 1, denominator: 3, bars: [1, 2], holds: [[1, 0]] },
      },
    },
    invalidPractice,
    scope,
  );
});

test("counts independent harmonic voices and reserves one for a metronome", () => {
  const holds = Array.from({ length: 64 }, () => harmonic);
  const output = new Output();
  const transport = transportFor(output.context, preview(holds), 1, false);
  try {
    transport.update();
    expect(output.oscillators).toHaveLength(64);
    expect(output.gains[0]?.gain.value).toBe(0.015);
  } finally {
    transport.dispose();
  }
  refused(preview([...holds, plain]), invalidTimeline);
  refused(preview(Array.from({ length: 16_385 }, () => harmonic)), invalidTimeline);
  const scope = previewScope(1, true, 100, "metronome");
  if (!scope) throw new Error("Missing practice scope.");
  refused(
    {
      ...preview(holds),
      practice: { ...scope, first: 0, last: 0, peak: 64, mode: "integral", beats: [[0, 24_000, 48_000, 72_000]] },
    },
    "The metronome needs one voice",
    scope,
  );
});

test("mute and solo leave both unison carriers on their own schedules until Stop", () => {
  const output = new Output();
  const transport = transportFor(output.context, preview([harmonic, { ...plain, part: "second" }]), 1, false);
  try {
    transport.update();
    const settings = { volume: 100, pan: 0, muted: false, solo: false };
    output.currentTime = 0.06;
    transport.setTrackMix(
      new Map([
        ["guitar", { ...settings, muted: true }],
        ["second", settings],
      ]),
    );
    expect(output.gains[1]?.gain.linearRampToValueAtTime).toHaveBeenLastCalledWith(0, 0.075);
    expect(output.gains[3]?.gain.linearRampToValueAtTime).not.toHaveBeenCalled();
    output.currentTime = 0.09;
    transport.setTrackMix(
      new Map([
        ["guitar", { ...settings, solo: true }],
        ["second", settings],
      ]),
    );
    expect(output.gains[1]?.gain.linearRampToValueAtTime).toHaveBeenLastCalledWith(1, 0.105);
    expect(output.gains[3]?.gain.linearRampToValueAtTime).toHaveBeenLastCalledWith(0, 0.105);
    expect(output.oscillators.map(({ type }) => type)).toEqual(["sine", "triangle"]);
    for (const source of output.oscillators) expect(source.stop).toHaveBeenCalledExactlyOnceWith(at(24_000));
  } finally {
    transport.dispose();
  }
  for (const source of output.oscillators) {
    expect(source.stop).toHaveBeenLastCalledWith();
    expect(source.disconnect).toHaveBeenCalledOnce();
  }
});

test("a retired Play cannot attach its late harmonic reply or silence a newer owner", async () => {
  vi.stubGlobal("AudioContext", Output);
  let markStarted: (() => void) | undefined;
  const started = new Promise<void>((resolve) => {
    markStarted = resolve;
  });
  let replyToPending: ((reply: Preview) => void) | undefined;
  const pending = new Promise<Preview>((resolve) => {
    replyToPending = resolve;
  });
  const changed = vi.fn();
  const ordinary = { ...preview([plain]), session: "other" };
  const player = new Player(async (call) => {
    if (call.session === "other") return ordinary;
    markStarted?.();
    return pending;
  }, changed);
  try {
    const stale = player.play("score", "1", 1, false);
    await started;
    const staleOutput = Output.latest;
    player.stop();
    await player.play("other", "1", 1, false);
    const liveOutput = Output.latest;
    replyToPending?.(preview([harmonic]));
    await stale;
    expect(staleOutput.close).toHaveBeenCalledOnce();
    expect(staleOutput.gains).toHaveLength(0);
    expect(staleOutput.oscillators).toHaveLength(0);
    expect(liveOutput.oscillators[0]?.type).toBe("triangle");
    expect(liveOutput.oscillators[0]?.disconnect).not.toHaveBeenCalled();
    expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing" }));
    player.stop();
    expect(liveOutput.oscillators[0]?.disconnect).toHaveBeenCalledOnce();
    expect(liveOutput.close).toHaveBeenCalledOnce();
    expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "idle" }));
  } finally {
    player.dispose();
    vi.unstubAllGlobals();
  }
});

test("a failed harmonic setup retires the earlier voice, envelope and output", async () => {
  vi.stubGlobal("AudioContext", Output);
  const create = Output.prototype.createOscillator;
  const setup = vi.spyOn(Output.prototype, "createOscillator").mockImplementation(function (this: Output) {
    const oscillator = create.call(this);
    if (this.oscillators.length === 2)
      oscillator.stop.mockImplementationOnce(() => {
        throw new Error("Cannot set end");
      });
    return oscillator;
  });
  const changed = vi.fn();
  const player = new Player(async () => preview([plain, harmonic]), changed);
  try {
    await player.play("score", "1", 1, false);
    expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "error", message: "Cannot set end" }));
    const output = Output.latest;
    expect(output.close).toHaveBeenCalledOnce();
    expect(output.gains[0]?.connect).not.toHaveBeenCalled();
    for (const node of [...output.oscillators, ...output.gains, output.mixer])
      expect(node.disconnect).toHaveBeenCalledOnce();
    for (const source of output.oscillators) expect(source.stop).toHaveBeenLastCalledWith();
  } finally {
    player.dispose();
    setup.mockRestore();
    vi.unstubAllGlobals();
  }
});
