import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { type PlaybackState, Player, type Preview, type PreviewCall } from "../src/playback/player.ts";
import { type PreviewClick, type PreviewLoop, practiceCountMeter } from "../src/playback/practice.ts";
import { connect } from "../src/session/port.ts";
import { integralPreview } from "./preview-fixture.ts";

class SilentNode {
  readonly connect = vi.fn<(target: object, output?: number, input?: number) => void>();
  readonly disconnect = vi.fn();
}

class SilentGain extends SilentNode {
  readonly gain = {
    value: 1,
    cancelScheduledValues: vi.fn(),
    setValueAtTime: vi.fn(),
    linearRampToValueAtTime: vi.fn(),
    exponentialRampToValueAtTime: vi.fn(),
  };
}

class SilentSource extends SilentNode {
  readonly frequency = { value: 0 };
  buffer: ReturnType<SilentContext["createBuffer"]> | null = null;
  onended: (() => void) | null = null;
  readonly start = vi.fn<(when: number) => void>();
  readonly stop = vi.fn<(when?: number) => void>();

  constructor(readonly kind: "guitar" | "click") {
    super();
  }
}

class SilentContext {
  static opened: SilentContext[] = [];
  static rate = 48_000;
  static onGain: ((output: SilentContext, gain: SilentGain) => void) | undefined;
  static onSource: ((output: SilentContext, source: SilentSource) => void) | undefined;
  readonly sampleRate = SilentContext.rate;
  readonly destination = {};
  readonly mixer = new SilentNode();
  readonly gains: SilentGain[] = [];
  readonly sources: SilentSource[] = [];
  readonly starts: { readonly source: SilentSource; readonly frame: number }[] = [];
  state = "suspended";
  currentTime = 0;
  onstatechange: (() => void) | null = null;

  constructor() {
    SilentContext.opened.push(this);
  }

  readonly resume = vi.fn(async () => {
    this.state = "running";
  });
  readonly close = vi.fn(async () => {
    this.state = "closed";
  });

  createChannelMerger() {
    return this.mixer;
  }

  createGain() {
    const gain = new SilentGain();
    this.gains.push(gain);
    SilentContext.onGain?.(this, gain);
    return gain;
  }

  createBuffer(_channels: number, length: number) {
    const samples = new Float32Array(length);
    return { length, getChannelData: () => samples };
  }

  createBufferSource() {
    // Limit buffer-backed sources to the AudioBufferSourceNode interface.
    const source = this.createSource("click");
    Reflect.deleteProperty(source, "frequency");
    return source;
  }

  createOscillator() {
    return this.createSource("guitar");
  }

  private createSource(kind: SilentSource["kind"]) {
    const source = new SilentSource(kind);
    source.start.mockImplementation((time) => this.recordStart(source, time));
    this.sources.push(source);
    SilentContext.onSource?.(this, source);
    return source;
  }

  recordStart(source: SilentSource, time: number) {
    this.starts.push({ source, frame: Math.round(time * this.sampleRate) });
  }
}

function context() {
  const output = SilentContext.opened.at(-1);
  if (!output) throw new Error("Missing silent output.");
  return output;
}

async function reach(output: SilentContext, frame: number) {
  output.currentTime = frame / output.sampleRate;
  await vi.advanceTimersByTimeAsync(20);
}

function attacks(output: SilentContext) {
  return output.starts.filter(({ source }) => source.kind === "guitar").map(({ frame }) => frame);
}

/** Every click in order. The stronger of the two buffers is the accent. */
function strikes(output: SilentContext) {
  const clicks = output.starts.filter(({ source }) => source.kind === "click");
  const peaks = clicks.map(({ source }) => Math.max(...(source.buffer?.getChannelData() ?? [])));
  const accent = Math.max(...peaks);
  return clicks.map(({ frame }, index) => [frame, peaks[index] === accent ? "accent" : "beat"]);
}

beforeEach(() => {
  SilentContext.opened = [];
  SilentContext.rate = 48_000;
  SilentContext.onGain = undefined;
  SilentContext.onSource = undefined;
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", SilentContext);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function duo(call: PreviewCall): Preview {
  const step = (call.rate * 50) / (call.practice?.percent ?? 100);
  const end = step * 4;
  const bars = [{ number: 1, start: 0, end }];
  const receipt = integralPreview(call, bars, 2);
  return {
    ...receipt,
    ...(receipt.practice?.click ? { practice: { ...receipt.practice, beats: [[0, step, step * 2, step * 3]] } } : {}),
    endFrame: end,
    bars,
    holds: [
      { part: "left", key: 64, velocity: 80, start: 0, end: step },
      { part: "right", key: 64, velocity: 80, start: 0, end: step },
      { part: "right", key: 64, velocity: 80, start: step, end: step * 2 },
    ],
    context: [{ meter: { beats: 4, unit: 4 }, cuts: [[0, "120"]] }],
    cursor: [
      [
        ["0", 0, 0],
        ["1", step, 0.25],
        ["4", end, 1],
      ],
    ],
  };
}

const rates = [
  { rate: 44_100, lead: 1_323, baseStep: 22_050 },
  { rate: 48_000, lead: 1_440, baseStep: 24_000 },
] as const;
const speeds = [100, 50] as const;
const clicks = [undefined, "countIn", "metronome", "both"] as const;

test.each(rates.flatMap((rate) => speeds.flatMap((speed) => clicks.map((click) => ({ ...rate, speed, click })))))(
  "Guitar duo at $rate Hz and $speed% in $click mode",
  async ({ rate, lead, baseStep, speed, click }) => {
    SilentContext.rate = rate;
    const prepare = vi.fn(async (call: PreviewCall) => duo(call));
    const changed = vi.fn<(state: PlaybackState) => void>();
    const player = new Player(prepare, changed);
    try {
      await player.play("duo", "7", 1, true, speed, click);
      const output = context();
      const step = speed === 100 ? baseStep : 2 * baseStep;
      const counts = click === "countIn" || click === "both";
      const runs = click === "metronome" || click === "both";
      const score = lead + (counts ? 4 * step : 0);
      expect(prepare).toHaveBeenCalledExactlyOnceWith({
        session: "duo",
        revision: "7",
        rate,
        practice: { percent: speed, startBar: 1, throughBar: 1, ...(click ? { click } : {}) },
      });
      if (counts) {
        expect(changed.mock.lastCall?.[0]).toEqual({
          phase: "playing",
          bar: null,
          progress: 0,
          countBeat: 0,
          countTotal: 4,
          countMeter: { beats: 4, unit: 4 },
          message: null,
        });
        for (let beat = 0; beat < 4; beat += 1) {
          expect(output.starts.filter(({ source }) => source.kind === "guitar")).toHaveLength(0);
          await reach(output, lead + step * beat);
          expect(changed.mock.lastCall?.[0]).toEqual({
            phase: "playing",
            bar: null,
            progress: 0,
            countBeat: beat + 1,
            countTotal: 4,
            countMeter: { beats: 4, unit: 4 },
            message: null,
          });
        }
        await reach(output, score - 1);
        expect(changed.mock.lastCall?.[0]?.countBeat).toBe(4);
        expect(output.starts.filter(({ source }) => source.kind === "guitar").map(({ frame }) => frame)).toEqual([
          score,
          score,
        ]);
      }
      await reach(output, score);
      expect(changed.mock.lastCall?.[0]).toMatchObject({
        phase: "playing",
        bar: 1,
        progress: 0,
        cursor: { occurrence: 0, frame: 0 },
        performed: { quarterTempo: speed === 100 ? "120" : "60" },
      });
      expect(changed.mock.lastCall?.[0]).not.toHaveProperty("countBeat");
      expect(changed.mock.lastCall?.[0]).not.toHaveProperty("countTotal");
      for (let beat = 1; beat <= 4; beat += 1) await reach(output, score + step * beat);
      expect(output.starts.filter(({ source }) => source.kind === "click").map(({ frame }) => frame)).toEqual([
        ...(counts ? [lead, lead + step, lead + 2 * step, lead + 3 * step] : []),
        ...(runs ? [score, score + step, score + 2 * step, score + 3 * step, score + 4 * step] : []),
      ]);
      const guitars = output.starts.filter(({ source }) => source.kind === "guitar");
      expect(guitars.map(({ frame }) => frame)).toEqual([
        score,
        score,
        score + step,
        score + 4 * step,
        score + 4 * step,
      ]);
      for (const { source } of guitars) expect(source.frequency.value).toBeCloseTo(329.6276, 4);
      expect(changed.mock.lastCall?.[0]?.bar).toBe(1);
      expect(changed.mock.lastCall?.[0]).not.toHaveProperty("countBeat");
      expect(SilentContext.opened).toHaveLength(1);
    } finally {
      player.dispose();
    }
    expect(context().close).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  },
);

test("eight-second count moves straight into a one-shot and plays through the silent tail", async () => {
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => {
    const plan = duo(call);
    return {
      ...plan,
      holds: plan.holds.map((hold) => ({ ...hold, start: hold.start + 48_000, end: hold.end + 48_000 })),
    };
  }, changed);
  try {
    await player.play("duo", "7", 1, false, 25, "countIn");
    const output = context();
    const lead = 1_440;
    const score = lead + 384_000;
    const attack = score + 48_000;
    for (const [beat, frame] of [1_440, 97_440, 193_440, 289_440].entries()) {
      // The startup timeout must already be cleared while the audio clock advances.
      await vi.advanceTimersByTimeAsync(2_000);
      await reach(output, frame);
      expect(changed.mock.lastCall?.[0]?.countBeat).toBe(beat + 1);
    }
    await reach(output, score);
    expect(changed.mock.lastCall?.[0]).toMatchObject({
      bar: 1,
      progress: 0,
      cursor: { frame: 0 },
      performed: { quarterTempo: "30" },
    });
    expect(output.starts.map(({ frame }) => frame)).toEqual([1_440, 97_440, 193_440, 289_440]);
    await reach(output, attack);
    await reach(output, attack + 96_000);
    await reach(output, score + 384_000 - 1);
    expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", cursor: { frame: 383_999 } });
    await reach(output, score + 384_000);
    expect(changed.mock.lastCall?.[0]).toEqual({ phase: "idle", bar: null, progress: 0, message: null });
    expect(output.close).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    player.dispose();
  }
});

/** One full 3/4 bar: an open E, then two silent quarters. */
function threeFour(call: PreviewCall): Preview {
  const step = (call.rate * 50) / (call.practice?.percent ?? 100);
  const end = step * 3;
  const bars = [{ number: 1, start: 0, end }];
  const receipt = integralPreview(call, bars, 1);
  return {
    ...receipt,
    ...(receipt.practice?.click
      ? { practice: { ...receipt.practice, beats: [[0, step, step * 2]], beatCounts: [3] } }
      : {}),
    endFrame: end,
    bars,
    holds: [{ part: "guitar", key: 64, velocity: 80, start: 0, end: step }],
    context: [{ meter: { beats: 3, unit: 4 }, cuts: [[0, "120"]] }],
    cursor: [
      [
        ["0", 0, 0],
        ["1", step, 0.25],
        ["3", end, 1],
      ],
    ],
  };
}

// Output frames of two successive rows and the downbeat after them, from the usual audio lead.
const threeFourFrames = [
  { rate: 44_100, speed: 50, first: [1_323, 45_423, 89_523], second: [133_623, 177_723, 221_823], third: 265_923 },
  { rate: 44_100, speed: 100, first: [1_323, 23_373, 45_423], second: [67_473, 89_523, 111_573], third: 133_623 },
  { rate: 48_000, speed: 50, first: [1_440, 49_440, 97_440], second: [145_440, 193_440, 241_440], third: 289_440 },
  { rate: 48_000, speed: 100, first: [1_440, 25_440, 49_440], second: [73_440, 97_440, 121_440], third: 145_440 },
] as const;

test.each(threeFourFrames.flatMap((frames) => clicks.map((click) => ({ ...frames, click }))))(
  "a looped 3/4 bar at $rate Hz and $speed% in $click mode",
  async ({ rate, speed, first, second, third, click }) => {
    SilentContext.rate = rate;
    const changed = vi.fn<(state: PlaybackState) => void>();
    const player = new Player(async (call) => threeFour(call), changed);
    const counts = click === "countIn" || click === "both";
    const runs = click === "metronome" || click === "both";
    try {
      await player.play("three", "7", 1, true, speed, click);
      const output = context();
      if (counts) {
        const count = {
          phase: "playing",
          bar: null,
          progress: 0,
          countTotal: 3,
          countMeter: { beats: 3, unit: 4 },
          message: null,
        };
        expect(changed.mock.lastCall?.[0]).toEqual({ ...count, countBeat: 0 });
        for (const [index, frame] of first.entries()) {
          await reach(output, frame);
          expect(changed.mock.lastCall?.[0]).toEqual({ ...count, countBeat: index + 1 });
          await reach(output, (first[index + 1] ?? second[0]) - 1);
          expect(changed.mock.lastCall?.[0]).toEqual({ ...count, countBeat: index + 1 });
        }
      }
      const pass = counts ? second : first;
      const next = counts ? third : second[0];
      for (const frame of [...pass, next]) {
        await reach(output, frame);
        expect(changed.mock.lastCall?.[0]).toMatchObject({
          phase: "playing",
          bar: 1,
          cursor: { occurrence: 0, frame: frame === next ? 0 : frame - pass[0] },
          performed: { meter: { beats: 3, unit: 4 }, quarterTempo: speed === 100 ? "120" : "60" },
        });
        expect(changed.mock.lastCall?.[0]).not.toHaveProperty("countBeat");
        expect(changed.mock.lastCall?.[0]).not.toHaveProperty("countTotal");
      }
      expect(attacks(output)).toEqual([pass[0], next]);
      const downbeats: readonly number[] = [first[0], second[0], third];
      expect(strikes(output)).toEqual(
        [...(counts ? first : []), ...(runs ? [...pass, next] : [])].map((frame) => [
          frame,
          downbeats.includes(frame) ? "accent" : "beat",
        ]),
      );
      expect(SilentContext.opened).toHaveLength(1);
    } finally {
      player.dispose();
    }
    expect(context().close).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  },
);

/** The same bar at 137 QPM and 48 kHz. One pass lasts exactly 8,640,000/137 frames. */
function fractionalThreeFour(call: PreviewCall): Preview {
  const { practice, ...request } = call;
  if (!practice) throw new Error("Missing practice request.");
  return {
    ...request,
    endFrame: 63_066,
    bars: [{ number: 1, start: 0, end: 63_066 }],
    holds: [{ part: "guitar", key: 64, velocity: 80, start: 0, end: 21_022 }],
    context: [{ meter: { beats: 3, unit: 4 }, cuts: [[0, "137"]] }],
    cursor: [
      [
        ["0", 0, 0],
        ["1", 21_022, 0.25],
        ["3", 63_066, 1],
      ],
    ],
    practice: {
      ...practice,
      first: 0,
      last: 0,
      peak: 1,
      mode: "fractional",
      beats: [[0, 21_022, 42_044]],
      beatCounts: [3],
      phase: {
        whole: 63_065,
        increment: 95,
        denominator: 137,
        bars: [68, 26],
        holds: [[68, 54]],
        ...(practice.click === "countIn" ? {} : { beats: [[68, 54, 40]] }),
        context: [[68]],
        cursor: [[68, 54, 26]],
      },
    },
  };
}

/** The nearest output frame after whole quarters at 137 QPM, each 2,880,000/137 frames long. */
const nearest = (quarters: number) => Number((2n * BigInt(quarters) * 2_880_000n + 137n) / 274n);

/** A full 2/4 bar at 137 QPM and 48 kHz, without display metadata. */
function fractionalTwoFour({ practice, ...request }: PreviewCall): Preview {
  if (!practice) throw new Error("Missing practice request.");
  return {
    ...request,
    endFrame: 42_044,
    bars: [{ number: 1, start: 0, end: 42_044 }],
    holds: [{ part: "guitar", key: 64, velocity: 80, start: 0, end: 21_022 }],
    practice: {
      ...practice,
      first: 0,
      last: 0,
      peak: 1,
      mode: "fractional",
      beats: [[0, 21_022]],
      beatCounts: [2],
      phase: {
        whole: 42_043,
        increment: 109,
        denominator: 137,
        bars: [68, 40],
        holds: [[68, 54]],
        ...(practice.click === "countIn" ? {} : { beats: [[68, 54]] }),
      },
    },
  };
}

test("a 2/4 loop keeps its count and recurring accents without display metadata through wrap 100", async () => {
  expect([0, 1, 2, 200, 201, 202].map(nearest)).toEqual([0, 21_022, 42_044, 4_204_380, 4_225_401, 4_246_423]);
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => fractionalTwoFour(call), changed);
  try {
    await player.play("two", "0", 1, true, 100, "both");
    const output = context();
    const count = [1_440, 22_462];
    for (const [index, frame] of count.entries()) {
      await reach(output, frame);
      expect(changed.mock.lastCall?.[0]).toMatchObject({ bar: null, countBeat: index + 1, countTotal: 2 });
    }

    const score = 43_484;
    const beats: number[] = [];
    for (let quarter = 0; quarter <= 202; quarter += 1) {
      const frame = score + nearest(quarter);
      await reach(output, frame);
      const state = changed.mock.lastCall?.[0];
      expect(state).toMatchObject({ phase: "playing", bar: 1 });
      expect(state).not.toHaveProperty("countBeat");
      expect(state).not.toHaveProperty("performed");
      expect(state).not.toHaveProperty("cursor");
      beats.push(frame);
    }
    expect(attacks(output)).toEqual(beats.filter((_, quarter) => quarter % 2 === 0));
    expect(strikes(output)).toEqual(
      [...count, ...beats].map((frame, quarter) => [frame, quarter % 2 === 0 ? "accent" : "beat"]),
    );
  } finally {
    player.dispose();
  }
});

test("a fractional 6/8 loop keeps its written count meter and exact pulses through pass 100", async () => {
  SilentContext.rate = 44_101;
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async ({ practice, ...call }) => {
    if (!practice) throw new Error("Missing practice request.");
    return {
      ...call,
      endFrame: 94_502,
      bars: [{ number: 1, start: 0, end: 94_502 }],
      holds: [{ part: "guitar", key: 64, velocity: 80, start: 0, end: 31_501 }],
      context: [{ meter: { beats: 6, unit: 8 }, cuts: [[0, "120"]] }],
      practice: {
        ...practice,
        first: 0,
        last: 0,
        peak: 1,
        mode: "fractional",
        beats: [[0, 47_251]],
        beatCounts: [2],
        phase: {
          whole: 94_502,
          increment: 1,
          denominator: 7,
          bars: [3, 4],
          holds: [[3, 1]],
          beats: [[3, 4]],
          context: [[7]], // Invalid recurring display token. The base context is valid.
        },
      },
    };
  }, changed);
  try {
    await player.play("six", "0", 1, true, 70, "both");
    const output = context();
    const count = [1_324, 48_575];
    for (const [index, frame] of count.entries()) {
      await reach(output, frame);
      expect(changed.mock.lastCall?.[0]).toMatchObject({
        countBeat: index + 1,
        countTotal: 2,
        countMeter: { beats: 6, unit: 8 },
      });
    }
    const pulses = [];
    for (let pulse = 0; pulse < 202; pulse += 1) {
      // Direct half-up rounding of pulse positions at a performed 84 QPM.
      const frame = 95_826 + Math.floor((pulse * 661_515 + 7) / 14);
      await reach(output, frame);
      pulses.push(frame);
      expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", bar: 1 });
      expect(changed.mock.lastCall?.[0]).not.toHaveProperty("countMeter");
      expect(changed.mock.lastCall?.[0]).not.toHaveProperty("performed");
    }
    expect(pulses.slice(200)).toEqual([9_546_040, 9_593_291]);
    expect(attacks(output)).toEqual(pulses.filter((_, index) => index % 2 === 0));
    expect(strikes(output)).toEqual(
      [...count, ...pulses].map((frame, index) => [frame, index % 2 === 0 ? "accent" : "beat"]),
    );
  } finally {
    player.dispose();
  }
});

test.each([
  { meter: { beats: 3, unit: 4 }, width: 3, supported: true },
  { meter: { beats: 9, unit: 8 }, width: 3, supported: true },
  { meter: { beats: 4, unit: 4 }, width: 4, supported: true },
  { meter: { beats: 12, unit: 8 }, width: 4, supported: true },
  { meter: { beats: 6, unit: 8 }, width: 2, supported: true },
  { meter: { beats: 9, unit: 8 }, width: 2, supported: false },
  { meter: { beats: 9, unit: 8 }, width: 4, supported: false },
  { meter: { beats: 12, unit: 8 }, width: 2, supported: false },
  { meter: { beats: 12, unit: 8 }, width: 3, supported: false },
  { meter: { beats: 12, unit: 16 }, width: 4, supported: false },
  { meter: undefined, width: 4, supported: false },
] as const)("checks written count meter $meter against $width pulses", ({ meter, width, supported }) => {
  expect(practiceCountMeter(meter, width)).toEqual(supported ? meter : undefined);
});

test.each([
  { name: "no context", context: undefined },
  {
    name: "an unmetered bar",
    context: [
      {
        meter: null,
        cuts: [
          [0, "120"],
          [24_000, "60"],
        ],
      },
    ],
  },
  {
    name: "an invalid meter",
    context: [
      {
        meter: { beats: "6", unit: 8 },
        cuts: [
          [0, "120"],
          [24_000, "60"],
        ],
      },
    ],
  },
  {
    name: "an unsupported meter",
    context: [
      {
        meter: { beats: 12, unit: 16 },
        cuts: [
          [0, "120"],
          [24_000, "60"],
        ],
      },
    ],
  },
  {
    name: "a mismatched count width",
    context: [
      {
        meter: { beats: 3, unit: 4 },
        cuts: [
          [0, "120"],
          [24_000, "60"],
        ],
      },
    ],
  },
])("a two-pulse count stays playable with $name", async ({ context: display }) => {
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => {
    const bars = [{ number: 1, start: 0, end: 120_000 }];
    const { practice, ...request } = integralPreview(call, bars, 1);
    if (!practice) throw new Error("Missing practice request.");
    return {
      ...request,
      bars,
      endFrame: 120_000,
      holds: [{ part: "guitar", key: 64, velocity: 80, start: 0, end: 24_000 }],
      ...(display === undefined ? {} : { context: display as unknown as NonNullable<Preview["context"]> }),
      practice: { ...practice, beats: [[0, 48_000]], beatCounts: [2] },
    };
  }, changed);
  try {
    await player.play("six", "0", 1, false, 100, "both");
    const output = context();
    const count = [1_440, 49_440];
    for (const [index, frame] of count.entries()) {
      await reach(output, frame);
      expect(changed.mock.lastCall?.[0]).toMatchObject({ countBeat: index + 1, countTotal: 2 });
      expect(changed.mock.lastCall?.[0]).not.toHaveProperty("countMeter");
    }
    for (const frame of [121_440, 145_440, 169_440]) await reach(output, frame);
    expect(strikes(output)).toEqual([
      [1_440, "accent"],
      [49_440, "beat"],
      [121_440, "accent"],
      [169_440, "beat"],
    ]);
    expect(attacks(output)).toEqual([121_440]);
  } finally {
    player.dispose();
  }
});

test.each(["countIn", "metronome", "both"] as const)(
  "a 3/4 loop at 137 QPM keeps its exact period through wrap 100 in %s mode",
  async (click) => {
    expect([0, 1, 2, 3, 300].map(nearest)).toEqual([0, 21_022, 42_044, 63_066, 6_306_569]);
    const count = click === "metronome" ? [] : [1_440, 22_462, 43_484];
    const score = click === "metronome" ? 1_440 : 64_506;
    const changed = vi.fn<(state: PlaybackState) => void>();
    const player = new Player(async (call) => fractionalThreeFour(call), changed);
    try {
      await player.play("fraction", "0", 1, true, 100, click);
      const output = context();
      for (const [index, frame] of count.entries()) {
        await reach(output, frame);
        expect(changed.mock.lastCall?.[0]).toMatchObject({ bar: null, countBeat: index + 1, countTotal: 3 });
      }
      const beats: number[] = [];
      for (let pass = 0; pass <= 100; pass += 1) {
        for (let beat = 0; beat < 3; beat += 1) {
          const elapsed = nearest(3 * pass + beat);
          await reach(output, score + elapsed);
          expect(changed.mock.lastCall?.[0]).toMatchObject({
            bar: 1,
            cursor: { frame: elapsed - nearest(3 * pass) },
          });
          expect(changed.mock.lastCall?.[0]).not.toHaveProperty("countBeat");
          beats.push(score + elapsed);
        }
      }
      expect(beats[300]).toBe(score + 6_306_569);
      expect(attacks(output)).toEqual(beats.filter((_, index) => index % 3 === 0));
      expect(strikes(output)).toEqual(
        [...count, ...(click === "countIn" ? [] : beats)].map((frame, index) => [
          frame,
          index % 3 === 0 ? "accent" : "beat",
        ]),
      );
    } finally {
      player.dispose();
    }
  },
);

test("a loop of 4/4 and 3/4 at 137 QPM keeps the beats of each bar through wrap 100", async () => {
  // One pass lasts exactly 20,160,000/137 frames. The reply carries no display data.
  const prepare = async ({ practice, ...request }: PreviewCall): Promise<Preview> => {
    if (!practice) throw new Error("Missing practice request.");
    return {
      ...request,
      endFrame: 147_153,
      bars: [
        { number: 1, start: 0, end: 84_088 },
        { number: 2, start: 84_088, end: 147_153 },
      ],
      holds: [{ part: "guitar", key: 64, velocity: 80, start: 0, end: 21_022 }],
      practice: {
        ...practice,
        first: 0,
        last: 1,
        peak: 1,
        mode: "fractional",
        beats: [
          [0, 21_022, 42_044, 63_066],
          [84_088, 105_109, 126_131],
        ],
        beatCounts: [4, 3],
        phase: {
          whole: 147_153,
          increment: 39,
          denominator: 137,
          bars: [68, 12, 107],
          holds: [[68, 54]],
          beats: [
            [68, 54, 40, 26],
            [12, 135, 121],
          ],
        },
      },
    };
  };
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(prepare, changed);
  try {
    await player.play("mixed", "0", 1, { throughBar: 2 }, 100, "both");
    const output = context();
    const count = [1_440, 22_462, 43_484, 64_506];
    for (const [index, frame] of count.entries()) {
      await reach(output, frame);
      expect(changed.mock.lastCall?.[0]).toMatchObject({ countBeat: index + 1, countTotal: 4 });
    }
    const beats: number[] = [];
    for (let quarter = 0; quarter <= 700; quarter += 1) {
      const frame = 85_528 + nearest(quarter);
      await reach(output, frame);
      expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", bar: quarter % 7 < 4 ? 1 : 2 });
      beats.push(frame);
    }
    expect(beats[700]).toBe(85_528 + 14_715_328);
    expect(attacks(output)).toEqual(beats.filter((_, quarter) => quarter % 7 === 0));
    expect(strikes(output)).toEqual([
      ...count.map((frame, beat) => [frame, beat === 0 ? "accent" : "beat"]),
      ...beats.map((frame, quarter) => [frame, quarter % 7 === 0 || quarter % 7 === 4 ? "accent" : "beat"]),
    ]);
  } finally {
    player.dispose();
  }
});

// 4/4 at 120 QPM, 3/4 that slows to 90 halfway through its second beat, then a silent 4/4 bar.
const mixedRows = [
  [0, 24_000, 48_000, 72_000],
  [96_000, 120_000, 148_000],
  [180_000, 212_000, 244_000, 276_000],
] as const;

function mixed(call: PreviewCall): Preview {
  const bars = [
    { number: 1, start: 0, end: 96_000 },
    { number: 2, start: 96_000, end: 180_000 },
    { number: 3, start: 180_000, end: 308_000 },
  ];
  const { practice, ...request } = integralPreview(call, bars, 1);
  if (!practice) throw new Error("Missing practice request.");
  const beats = mixedRows.slice(practice.first, (practice.click === "countIn" ? practice.first : practice.last) + 1);
  const beatCounts = beats.map((row) => row.length);
  return {
    ...request,
    endFrame: 308_000,
    bars,
    holds: [
      { part: "guitar", key: 64, velocity: 80, start: 0, end: 24_000 },
      { part: "guitar", key: 67, velocity: 80, start: 96_000, end: 120_000 },
    ],
    context: [
      { meter: { beats: 4, unit: 4 }, cuts: [[0, "120"]] },
      {
        meter: { beats: 3, unit: 4 },
        cuts: [
          [96_000, "120"],
          [132_000, "90"],
        ],
      },
      { meter: { beats: 4, unit: 4 }, cuts: [[180_000, "90"]] },
    ],
    practice: { ...practice, beats, ...(beatCounts.includes(3) ? { beatCounts } : {}) },
  };
}

test.each([
  { start: 1, loop: false, count: [1_440, 25_440, 49_440, 73_440], score: 97_440 },
  { start: 1, loop: { throughBar: 3 }, count: [1_440, 25_440, 49_440, 73_440], score: 97_440 },
  { start: 2, loop: false, count: [1_440, 25_440, 53_440], score: 85_440 },
  { start: 2, loop: { throughBar: 3 }, count: [1_440, 25_440, 53_440], score: 85_440 },
  { start: 3, loop: false, count: [1_440, 33_440, 65_440, 97_440], score: 129_440 },
] satisfies readonly { start: number; loop: PreviewLoop; count: number[]; score: number }[])(
  "the first bar alone sets the count before mixed meters from bar $start with loop $loop",
  async ({ start, loop, count, score }) => {
    const changed = vi.fn<(state: PlaybackState) => void>();
    const player = new Player(async (call) => mixed(call), changed);
    const rows = mixedRows.slice(start - 1);
    const from = rows[0]?.[0] ?? 0;
    try {
      await player.play("mixed", "0", start, loop, 100, "both");
      const output = context();
      expect(changed.mock.lastCall?.[0]).toMatchObject({
        countBeat: 0,
        countTotal: count.length,
        countMeter: { beats: count.length, unit: 4 },
      });
      for (const [index, frame] of count.entries()) {
        await reach(output, frame);
        expect(changed.mock.lastCall?.[0]).toMatchObject({ countBeat: index + 1, countTotal: count.length });
      }
      for (const [index, row] of rows.entries()) {
        for (const [beat, frame] of row.entries()) {
          await reach(output, score + frame - from);
          expect(changed.mock.lastCall?.[0]).toMatchObject({
            bar: start + index,
            performed: { meter: { beats: row.length, unit: 4 } },
          });
          if (beat === 0) expect(changed.mock.lastCall?.[0]?.progress).toBe(0);
          expect(changed.mock.lastCall?.[0]).not.toHaveProperty("countTotal");
          if (frame !== 120_000) continue;
          await reach(output, score + 131_999 - from);
          expect(changed.mock.lastCall?.[0]?.performed?.quarterTempo).toBe("120");
          await reach(output, score + 132_000 - from);
          expect(changed.mock.lastCall?.[0]?.performed?.quarterTempo).toBe("90");
        }
      }
      const end = score + 308_000 - from;
      await reach(output, end);
      if (loop) expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", bar: start, progress: 0 });
      else expect(changed.mock.lastCall?.[0]).toEqual({ phase: "idle", bar: null, progress: 0, message: null });
      expect(strikes(output)).toEqual([
        ...count.map((frame, beat) => [frame, beat === 0 ? "accent" : "beat"]),
        ...rows.flatMap((row) => row.map((frame, beat) => [score + frame - from, beat === 0 ? "accent" : "beat"])),
        ...(loop ? [[end, "accent"]] : []),
      ]);
      expect(attacks(output)).toEqual([
        ...[0, 96_000].filter((frame) => frame >= from).map((frame) => score + frame - from),
        ...(loop ? [end] : []),
      ]);
    } finally {
      player.dispose();
    }
  },
);

test.each(["stop", "dispose", "replace"] as const)(
  "%s during a 3/4 count wins over its queued start",
  async (action) => {
    const changed = vi.fn<(state: PlaybackState) => void>();
    const player = new Player(async (call) => threeFour(call), changed);
    try {
      await player.play("three", "7", 1, true, 50, "both");
      const output = context();
      for (const frame of [1_440, 49_440, 97_440, 145_439]) await reach(output, frame);
      expect(changed.mock.lastCall?.[0]).toMatchObject({ countBeat: 3, countTotal: 3 });
      // The opening note and its downbeat already wait in the audio queue.
      expect(output.starts.map(({ frame }) => frame)).toEqual([1_440, 49_440, 97_440, 145_440, 145_440]);
      changed.mockClear();
      if (action === "stop") player.stop();
      if (action === "dispose") player.dispose();
      if (action === "replace") await player.play("new", "7", 1, true, 50);
      await reach(output, 145_440);
      await vi.advanceTimersByTimeAsync(2_000);
      expect(output.sources).toHaveLength(5);
      expect(output.sources.every((source) => source.disconnect.mock.calls.length === 1)).toBe(true);
      expect(output.gains.every((gain) => gain.disconnect.mock.calls.length === 1)).toBe(true);
      expect(output.close).toHaveBeenCalledOnce();
      expect(changed.mock.calls.some(([state]) => "countBeat" in state || "countTotal" in state)).toBe(false);
      expect(vi.getTimerCount()).toBe(action === "replace" ? 1 : 0);
      if (action === "stop") {
        expect(changed.mock.calls).toEqual([[{ phase: "idle", bar: null, progress: 0, message: null }]]);
      }
      if (action === "dispose") expect(changed).not.toHaveBeenCalled();
      if (action === "replace") expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", bar: 1 });
    } finally {
      player.dispose();
    }
  },
);

const steppedWire = [
  {
    rate: 44_100,
    lead: 1_323,
    frames: [82_774, 116_225, 145_080, 176_580, 208_080],
    tokens: [3_295, 8_142, 7_577, 7_577, 7_577],
    whole: 125_306,
    increment: 4_282,
    denominator: 14_803,
    wrap100: 12_530_629,
    offBeat: [163_980, 7_577],
  },
  {
    rate: 48_000,
    lead: 1_440,
    frames: [90_094, 126_503, 157_910, 192_196, 226_482],
    tokens: [36_035, 99_046, 74_299, 44_693, 15_087],
    whole: 136_387,
    increment: 82_673,
    denominator: 103_621,
    wrap100: 13_638_780,
    offBeat: [178_482, 15_087],
  },
] as const;

/**
 * Three quarters at 137 precede 113, 131, two half-quarters at 100 and 150,
 * then 120. The split quarter takes exactly as long as a full quarter at 120.
 */
function steppedOracle(rate: number) {
  const divisor = 7n * 137n * 113n * 131n * 120n;
  const quarter = (tempo: bigint) => (600n * BigInt(rate) * divisor) / (7n * tempo);
  const prefix = 3n * quarter(137n);
  const offsets = [0n, quarter(113n), quarter(113n) + quarter(131n)];
  const third = offsets[2] ?? 0n;
  const edges = [
    ...offsets,
    third + quarter(120n),
    third + 2n * quarter(120n),
    third + (3n * BigInt(rate) * divisor) / 7n,
  ];
  const period = edges[4] ?? 0n;
  return (pass: number, beat: number) =>
    Number((2n * (prefix + BigInt(pass) * period + (edges[beat] ?? 0n)) + divisor) / (2n * divisor));
}

function stepped(call: PreviewCall, step: (typeof steppedWire)[number]): Preview {
  const [from, beat1, beat2, beat3, to] = step.frames;
  const [token0, token1, token2, token3, endToken] = step.tokens;
  const beats = [from, beat1, beat2, beat3] as const;
  const tokens = [token0, token1, token2, token3] as const;
  return {
    session: call.session,
    revision: call.revision,
    rate: call.rate,
    endFrame: to,
    bars: [
      { number: 1, start: 0, end: from },
      { number: 2, start: from, end: to },
    ],
    holds: [
      { part: "guitar", key: 60, velocity: 80, start: from, end: beat1 },
      { part: "guitar", key: 64, velocity: 80, start: beat1, end: beat2 },
      { part: "guitar", key: 67, velocity: 80, start: beat2, end: beat3 },
      { part: "guitar", key: 62, velocity: 80, start: beat3, end: to },
    ],
    context: [
      { meter: { beats: 3, unit: 4 }, cuts: [[0, "137"]] },
      {
        meter: { beats: 4, unit: 4 },
        cuts: [
          [from, "113"],
          [beat1, "131"],
          [beat2, "100"],
          [step.offBeat[0], "150"],
          [beat3, "120"],
        ],
      },
    ],
    cursor: [
      [
        ["0", 0, 0],
        ["3", from, 1],
      ],
      [
        ["0", from, 0],
        ["1", beat1, 0.25],
        ["2", beat2, 0.5],
        ["3", beat3, 0.75],
        ["4", to, 1],
      ],
    ],
    practice: {
      percent: 70,
      startBar: 2,
      throughBar: 2,
      first: 1,
      last: 1,
      peak: 1,
      mode: "fractional",
      click: "both",
      beats: [beats],
      phase: {
        whole: step.whole,
        increment: step.increment,
        denominator: step.denominator,
        bars: [token0, endToken],
        holds: [
          [token0, token1],
          [token1, token2],
          [token2, token3],
          [token3, endToken],
        ],
        beats: [tokens],
        context: [[token0, token1, token2, step.offBeat[1], token3]],
        cursor: [[token0, token1, token2, token3, endToken]],
      },
    },
  };
}

test.each(steppedWire)("mirrors the stepped first bar at $rate Hz and holds phase through wrap 100", async (step) => {
  SilentContext.rate = step.rate;
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => stepped(call, step), changed);
  try {
    await player.play("steps", "0", 2, true, 70, "both");
    const output = context();
    const from = step.frames[0];
    const expected = steppedOracle(step.rate);
    expect(step.frames).toEqual([0, 1, 2, 3, 4].map((beat) => expected(0, beat)));
    expect(expected(100, 0) - from).toBe(step.wrap100);
    expect(expected(0, 5)).toBe(step.offBeat[0]);
    const score = step.lead + step.frames[4] - from;
    const count = step.frames.slice(0, 4).map((frame) => step.lead + frame - from);
    for (const frame of count) await reach(output, frame);
    const attacks: number[] = [];
    for (let pass = 0; pass <= 100; pass += 1) {
      for (let beat = 0; beat < 4; beat += 1) {
        const frame = score + expected(pass, beat) - from;
        await reach(output, frame);
        const relative = expected(pass, beat) - expected(pass, 0);
        const position = changed.mock.lastCall?.[0];
        expect(position?.cursor?.frame).toBe(from + relative);
        expect(position?.cursor?.anchors[beat]?.[1]).toBe(from + relative);
        expect(position?.performed?.quarterTempo).toBe(["791/10", "917/10", "70", "84"][beat]);
        attacks.push(frame);
        if (beat === 2) {
          const cut = score + expected(pass, 5) - from;
          await reach(output, cut - 1);
          expect(changed.mock.lastCall?.[0]?.performed?.quarterTempo).toBe("70");
          await reach(output, cut);
          expect(changed.mock.lastCall?.[0]?.performed?.quarterTempo).toBe("105");
        }
      }
    }
    expect(output.starts.filter(({ source }) => source.kind === "guitar").map(({ frame }) => frame)).toEqual(attacks);
    expect(output.starts.filter(({ source }) => source.kind === "click").map(({ frame }) => frame)).toEqual([
      ...count,
      ...attacks,
    ]);
  } finally {
    player.dispose();
  }
});

const badClickReplies: readonly [
  description: string,
  fault: (plan: Preview, receipt: object, phase: object) => unknown,
][] = [
  ["root click", (plan) => ({ ...plan, click: null })],
  ["root beats", (plan) => ({ ...plan, beats: [] })],
  ["missing click echo", (plan, receipt) => ({ ...plan, practice: { ...receipt, click: undefined } })],
  ["wrong click echo", (plan, receipt) => ({ ...plan, practice: { ...receipt, click: "metronome" } })],
  ["null click echo", (plan, receipt) => ({ ...plan, practice: { ...receipt, click: null } })],
  ["wrong speed", (plan, receipt) => ({ ...plan, practice: { ...receipt, percent: 80 } })],
  ["wrong session", (plan) => ({ ...plan, session: "other" })],
  ["wrong revision", (plan) => ({ ...plan, revision: "1" })],
  ["wrong rate", (plan) => ({ ...plan, rate: 44_100 })],
  ["wrong range", (plan, receipt) => ({ ...plan, practice: { ...receipt, throughBar: 3 } })],
  ["missing beats", (plan, receipt) => ({ ...plan, practice: { ...receipt, beats: undefined } })],
  ["null beats", (plan, receipt) => ({ ...plan, practice: { ...receipt, beats: null } })],
  ["missing row", (plan, receipt) => ({ ...plan, practice: { ...receipt, beats: [] } })],
  [
    "extra row",
    (plan, receipt) => ({ ...plan, practice: { ...receipt, beats: [[90_094, 126_503, 157_910, 192_196], []] } }),
  ],
  ["missing column", (plan, receipt) => ({ ...plan, practice: { ...receipt, beats: [[90_094, 126_503, 157_910]] } })],
  [
    "fractional frame",
    (plan, receipt) => ({ ...plan, practice: { ...receipt, beats: [[90_094, 126_503.5, 157_910, 192_196]] } }),
  ],
  [
    "inexact downbeat",
    (plan, receipt) => ({ ...plan, practice: { ...receipt, beats: [[90_095, 126_503, 157_910, 192_196]] } }),
  ],
  [
    "reversed beat",
    (plan, receipt) => ({ ...plan, practice: { ...receipt, beats: [[90_094, 126_503, 126_500, 192_196]] } }),
  ],
  [
    "collapsed end",
    (plan, receipt) => ({ ...plan, practice: { ...receipt, beats: [[90_094, 126_503, 157_910, 226_481]] } }),
  ],
  [
    "collapsed recurrence",
    (plan, receipt) => ({ ...plan, practice: { ...receipt, beats: [[90_094, 126_503, 126_505, 192_196]] } }),
  ],
  [
    "collapsed end recurrence",
    (plan, receipt) => ({ ...plan, practice: { ...receipt, beats: [[90_094, 126_503, 157_910, 226_480]] } }),
  ],
  [
    "phase click",
    (plan, receipt, phase) => ({ ...plan, practice: { ...receipt, phase: { ...phase, click: "both" } } }),
  ],
  [
    "missing phase row",
    (plan, receipt, phase) => ({ ...plan, practice: { ...receipt, phase: { ...phase, beats: [] } } }),
  ],
  [
    "null phase beats",
    (plan, receipt, phase) => ({ ...plan, practice: { ...receipt, phase: { ...phase, beats: null } } }),
  ],
  [
    "bad rank",
    (plan, receipt, phase) => ({
      ...plan,
      practice: { ...receipt, phase: { ...phase, beats: [[36_035, 99_046, 103_621, 44_693]] } },
    }),
  ],
  [
    "wrong first token",
    (plan, receipt, phase) => ({
      ...plan,
      practice: { ...receipt, phase: { ...phase, beats: [[36_036, 99_046, 74_299, 44_693]] } },
    }),
  ],
];

test.each(badClickReplies)("refuses %s before graph construction", async (_description, fault) => {
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => {
    const plan = stepped(call, steppedWire[1]);
    if (plan.practice?.mode !== "fractional") throw new Error("Missing test fixture phase.");
    return fault(plan, plan.practice, plan.practice.phase) as Preview;
  }, changed);
  await player.play("steps", "0", 2, true, 70, "both");
  expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "error", bar: null });
  expect(context().gains).toHaveLength(0);
  expect(context().starts).toHaveLength(0);
  expect(context().close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);
});

async function refusesCounts(
  prepare: (call: PreviewCall) => Preview,
  fault: (receipt: object, phase: object | undefined) => object,
  { start = 1, loop = true, click }: { start?: number; loop?: PreviewLoop; click?: PreviewClick },
) {
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => {
    const plan = prepare(call);
    if (!plan.practice) throw new Error("Missing practice receipt.");
    return { ...plan, practice: fault(plan.practice, plan.practice.phase) } as Preview;
  }, changed);
  await player.play("counts", "0", start, loop, 100, click);
  expect(changed.mock.lastCall?.[0]).toEqual({
    phase: "error",
    bar: null,
    progress: 0,
    message: "MIDI preview returned invalid practice timing.",
  });
  expect(context().gains).toHaveLength(0);
  expect(context().sources).toHaveLength(0);
  expect(context().close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);
}

const [, threeBeats, fourBeats] = mixedRows;
const padded = [...threeBeats, 164_000];
const badCounts: readonly [description: string, fault: (receipt: object) => object][] = [
  ["null counts", (receipt) => ({ ...receipt, beatCounts: null })],
  ["undefined counts", (receipt) => ({ ...receipt, beatCounts: undefined })],
  ["empty counts", (receipt) => ({ ...receipt, beatCounts: [] })],
  ["a bare count", (receipt) => ({ ...receipt, beatCounts: 3 })],
  ["an object of counts", (receipt) => ({ ...receipt, beatCounts: { 0: 3, 1: 4, length: 2 } })],
  ["a count written as text", (receipt) => ({ ...receipt, beatCounts: [3, "4"] })],
  ["a fractional count", (receipt) => ({ ...receipt, beatCounts: [3, 4.5] })],
  ["a null count", (receipt) => ({ ...receipt, beatCounts: [3, null] })],
  ["a hole before the last count", (receipt) => ({ ...receipt, beatCounts: Object.assign(new Array(2), { 1: 4 }) })],
  ["a hole after the first count", (receipt) => ({ ...receipt, beatCounts: Object.assign(new Array(2), { 0: 3 }) })],
  ["a count of zero", (receipt) => ({ ...receipt, beats: [threeBeats, []], beatCounts: [3, 0] })],
  ["a count of one", (receipt) => ({ ...receipt, beats: [threeBeats, [180_000]], beatCounts: [3, 1] })],
  ["a count of five", (receipt) => ({ ...receipt, beats: [threeBeats, [...fourBeats, 292_000]], beatCounts: [3, 5] })],
  ["too few counts", (receipt) => ({ ...receipt, beatCounts: [3] })],
  ["too many counts", (receipt) => ({ ...receipt, beatCounts: [3, 4, 4] })],
  ["swapped counts", (receipt) => ({ ...receipt, beatCounts: [4, 3] })],
  ["one count of three too many", (receipt) => ({ ...receipt, beatCounts: [3, 3] })],
  ["redundant counts of four", (receipt) => ({ ...receipt, beats: [padded, fourBeats], beatCounts: [4, 4] })],
  [
    "a three-column row without counts",
    (receipt) => {
      const legacy = { ...receipt };
      Reflect.deleteProperty(legacy, "beatCounts");
      return legacy;
    },
  ],
  ["four columns counted as three", (receipt) => ({ ...receipt, beats: [padded, fourBeats] })],
  ["three columns counted as four", (receipt) => ({ ...receipt, beats: [threeBeats, fourBeats.slice(0, 3)] })],
  ["an inexact 3/4 downbeat", (receipt) => ({ ...receipt, beats: [[96_001, 120_000, 148_000], fourBeats] })],
  ["a reversed 3/4 beat", (receipt) => ({ ...receipt, beats: [[96_000, 148_000, 120_000], fourBeats] })],
  ["a one-frame third beat", (receipt) => ({ ...receipt, beats: [[96_000, 120_000, 179_999], fourBeats] })],
];

test.each(badCounts)("refuses %s before graph construction", (_description, fault) =>
  refusesCounts(mixed, fault, { start: 2, loop: { throughBar: 3 }, click: "both" }),
);

const badPhaseCounts: readonly [description: string, fault: (receipt: object, phase: object | undefined) => object][] =
  [
    ["phase counts", (receipt, phase) => ({ ...receipt, phase: { ...phase, beatCounts: [3] } })],
    ["null phase counts", (receipt, phase) => ({ ...receipt, phase: { ...phase, beatCounts: null } })],
    [
      "a four-column 3/4 phase row",
      (receipt, phase) => ({ ...receipt, phase: { ...phase, beats: [[68, 54, 40, 26]] } }),
    ],
    ["a two-column 3/4 phase row", (receipt, phase) => ({ ...receipt, phase: { ...phase, beats: [[68, 54]] } })],
    ["a wrong 3/4 phase downbeat", (receipt, phase) => ({ ...receipt, phase: { ...phase, beats: [[67, 54, 40]] } })],
    [
      "a 3/4 phase token out of range",
      (receipt, phase) => ({ ...receipt, phase: { ...phase, beats: [[68, 54, 137]] } }),
    ],
    ["a broken 3/4 seam", (receipt, phase) => ({ ...receipt, phase: { ...phase, bars: [68, 27] } })],
    // Two frames before the bar end on the first pass become one on a later pass.
    ["a third beat that shrinks on a later pass", (receipt) => ({ ...receipt, beats: [[0, 21_022, 63_064]] })],
  ];

test.each(badPhaseCounts)("refuses %s before graph construction", (_description, fault) =>
  refusesCounts(fractionalThreeFour, fault, { click: "both" }),
);

const badTwoFour: readonly [description: string, fault: (receipt: object, phase: object | undefined) => object][] = [
  ["a single column counted as two", (receipt) => ({ ...receipt, beats: [[0]] })],
  ["three columns counted as two", (receipt) => ({ ...receipt, beats: [[0, 21_022, 30_000]] })],
  ["a hole in a two-column frame row", (receipt) => ({ ...receipt, beats: [Object.assign(new Array(2), { 0: 0 })] })],
  ["a late 2/4 downbeat", (receipt) => ({ ...receipt, beats: [[1, 21_022]] })],
  ["a beat at the exclusive 2/4 end", (receipt) => ({ ...receipt, beats: [[0, 42_044]] })],
  [
    "a two-column row with legacy counts",
    (receipt) => {
      const legacy = { ...receipt };
      Reflect.deleteProperty(legacy, "beatCounts");
      return legacy;
    },
  ],
  ["a three-column 2/4 phase row", (receipt, phase) => ({ ...receipt, phase: { ...phase, beats: [[68, 54, 40]] } })],
  ["a wrong 2/4 phase downbeat", (receipt, phase) => ({ ...receipt, phase: { ...phase, beats: [[67, 54]] } })],
  ["an out-of-range 2/4 phase token", (receipt, phase) => ({ ...receipt, phase: { ...phase, beats: [[68, 137]] } })],
  ["a second beat that shrinks on a later pass", (receipt) => ({ ...receipt, beats: [[0, 42_042]] })],
];

test.each(badTwoFour)("refuses %s before graph construction", (_description, fault) =>
  refusesCounts(fractionalTwoFour, fault, { click: "both" }),
);

test.each(
  [null, undefined, [], [4]].flatMap((beatCounts) =>
    (["countIn", "metronome", "both"] as const).map((click) => ({ beatCounts, click })),
  ),
)("refuses 4/4 counts of $beatCounts in $click mode", ({ beatCounts, click }) =>
  refusesCounts(duo, (receipt) => ({ ...receipt, beatCounts }), { click }),
);

test("a count-in alone refuses counts for bars outside its one row", async () => {
  const scope = { start: 2, loop: { throughBar: 3 }, click: "countIn" } as const;
  await refusesCounts(mixed, (receipt) => ({ ...receipt, beatCounts: [3, 4] }), scope);
  await refusesCounts(fractionalThreeFour, (receipt, phase) => ({ ...receipt, phase: { ...phase, beatCounts: [3] } }), {
    click: "countIn",
  });
});

/** A list of counts that reports every entry the window reads. */
function watched(values: readonly number[]) {
  const read = vi.fn<(index: number) => void>();
  const beatCounts: number[] = [];
  for (const [index, value] of values.entries()) {
    const get = () => {
      read(index);
      return value;
    };
    Object.defineProperty(beatCounts, index, { configurable: true, enumerable: true, get });
  }
  return { beatCounts, read };
}

const countedSelections = [
  { click: "countIn", start: 2, loop: { throughBar: 3 }, counts: [3] },
  { click: "metronome", start: 2, loop: { throughBar: 3 }, counts: [3, 4] },
  { click: "both", start: 2, loop: { throughBar: 3 }, counts: [3, 4] },
  { click: "countIn", start: 2, loop: false, counts: [3] },
  { click: "metronome", start: 1, loop: false, counts: [4, 3, 4] },
  { click: "both", start: 1, loop: false, counts: [4, 3, 4] },
] as const;

test.each(countedSelections)(
  "reads each count of $counts once for $click from bar $start with loop $loop",
  async ({ click, start, loop, counts }) => {
    const changed = vi.fn<(state: PlaybackState) => void>();
    const { beatCounts, read } = watched(counts);
    const player = new Player(async (call) => {
      const plan = mixed(call);
      return { ...plan, practice: { ...plan.practice, beatCounts } } as Preview;
    }, changed);
    try {
      await player.play("mixed", "0", start, loop, 100, click);
      expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing" });
      expect(read.mock.calls).toEqual(counts.map((_count, index) => [index]));
    } finally {
      player.dispose();
    }
  },
);

test.each(
  countedSelections.flatMap(({ counts, ...scope }) => [
    { ...scope, counts: [...counts, 4] },
    { ...scope, counts: counts.slice(0, -1) },
  ]),
)("refuses $counts unread for $click from bar $start with loop $loop", async ({ counts, ...scope }) => {
  const { beatCounts, read } = watched(counts);
  await refusesCounts(mixed, (receipt) => ({ ...receipt, beatCounts }), scope);
  expect(read).not.toHaveBeenCalled();
});

test.each([{ beatCounts: null }, { beatCounts: [3] }, { beatCounts: [4] }])(
  "refuses counts of $beatCounts without a click request",
  ({ beatCounts }) => refusesCounts(threeFour, (receipt) => ({ ...receipt, beatCounts }), {}),
);

test.each(["both", undefined] as const)("refuses counts at the reply root in %s mode", async (click) => {
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => ({ ...threeFour(call), beatCounts: [3] }), changed);
  await player.play("three", "7", 1, true, 100, click);
  expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "error", message: expect.stringMatching(/invalid/) });
  expect(context().gains).toHaveLength(0);
  expect(context().close).toHaveBeenCalledOnce();
});

test.each([null, "off", "Both", 1, { countIn: true }])("refuses a JavaScript click mode of %j", async (click) => {
  const prepare = vi.fn(async (call: PreviewCall) => duo(call));
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(prepare, changed);
  await player.play("duo", "7", 1, false, 100, click as PreviewClick);
  expect(changed.mock.lastCall?.[0]?.phase).toBe("error");
  expect(prepare).not.toHaveBeenCalled();
  expect(SilentContext.opened).toHaveLength(0);
});

const clickFields = ["click", "beats", "beatCounts"] as const;

test.each(clickFields)("rejects an unsolicited practice %s field even when null", async (field) => {
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => {
    const plan = duo(call);
    return { ...plan, practice: { ...plan.practice, [field]: null } } as Preview;
  }, changed);
  await player.play("duo", "7", 1, true);
  expect(changed.mock.lastCall?.[0]?.phase).toBe("error");
  expect(context().gains).toHaveLength(0);
});

test.each(["countIn", "metronome", "both"] as const)("admission for %s on a compatibility loop", async (click) => {
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => {
    const plan = duo(call);
    return { ...plan, practice: { ...plan.practice, mode: "compatibility" } } as Preview;
  }, changed);
  try {
    await player.play("duo", "7", 1, true, 100, click);
    const output = context();
    if (click === "countIn") {
      expect(changed.mock.lastCall?.[0]?.countBeat).toBe(0);
      for (const frame of [1_440, 25_440, 49_440, 73_440, 97_440]) await reach(output, frame);
      expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", compatibility: true });
    } else {
      expect(changed.mock.lastCall?.[0]).toMatchObject({
        phase: "error",
        message: expect.stringMatching(/metronome/i),
      });
      expect(output.gains).toHaveLength(0);
      expect(output.starts).toHaveLength(0);
    }
  } finally {
    player.dispose();
  }
});

test.each(["off", "countIn"] as const)("rejects fractional phase beats when %s", async (mode) => {
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => {
    const plan = stepped(call, steppedWire[1]);
    if (plan.practice?.mode !== "fractional") throw new Error("Missing test fixture phase.");
    const { click: _click, beats, ...practice } = plan.practice;
    return mode === "off"
      ? { ...plan, practice }
      : { ...plan, practice: { ...practice, click: "countIn" as const, ...(beats ? { beats } : {}) } };
  }, changed);
  await player.play("steps", "0", 2, true, 70, mode === "off" ? undefined : mode);
  expect(changed.mock.lastCall?.[0]?.phase).toBe("error");
  expect(context().gains).toHaveLength(0);
});

test("copies validated beat data and keeps missing display independent of click and score audio", async () => {
  const changed = vi.fn<(state: PlaybackState) => void>();
  const received = stepped({ session: "steps", revision: "0", rate: 48_000 }, steppedWire[1]);
  if (received.practice?.mode !== "fractional") throw new Error("Missing test fixture phase.");
  const { cursor: _cursor, ...plan } = structuredClone(received);
  const player = new Player(async () => ({ ...plan, context: null }) as unknown as Preview, changed);
  try {
    await player.play("steps", "0", 2, true, 70, "both");
    // Neither display replacement nor mutating the old packet can move a required attack.
    Reflect.set(plan.practice?.beats?.[0] ?? [], 1, 200_000);
    if (plan.practice?.mode !== "fractional") throw new Error("Missing cloned phase.");
    Reflect.set(plan.practice.phase.beats?.[0] ?? [], 1, 0);
    const output = context();
    for (const frame of [1_440, 37_849, 69_256, 103_542, 137_828, 174_237]) await reach(output, frame);
    expect(output.starts.filter(({ source }) => source.kind === "click").map(({ frame }) => frame)).toEqual([
      1_440, 37_849, 69_256, 103_542, 137_828, 174_237,
    ]);
    expect(changed.mock.lastCall?.[0]).toMatchObject({
      bar: 2,
      time: { frame: 126_503, rate: 48_000, endFrame: 226_482 },
    });
    expect(changed.mock.lastCall?.[0]).not.toHaveProperty("cursor");
    expect(changed.mock.lastCall?.[0]).not.toHaveProperty("performed");
  } finally {
    player.dispose();
  }
});

test("copies the 3/4 counts and keeps them without display data", async () => {
  const changed = vi.fn<(state: PlaybackState) => void>();
  let received: Preview | undefined;
  const player = new Player(async (call) => {
    received = structuredClone(mixed(call));
    return { ...received, context: null } as unknown as Preview;
  }, changed);
  try {
    await player.play("mixed", "0", 2, { throughBar: 3 }, 100, "both");
    Reflect.set(received?.practice?.beatCounts ?? [], 0, 4);
    Reflect.set(received?.practice?.beats?.[0] ?? [], 2, 170_000);
    const output = context();
    for (const [index, frame] of [1_440, 25_440, 53_440].entries()) {
      await reach(output, frame);
      expect(changed.mock.lastCall?.[0]).toMatchObject({ countBeat: index + 1, countTotal: 3 });
    }
    for (const frame of [85_440, 109_440, 137_440, 169_440]) await reach(output, frame);
    expect(strikes(output)).toEqual([
      [1_440, "accent"],
      [25_440, "beat"],
      [53_440, "beat"],
      [85_440, "accent"],
      [109_440, "beat"],
      [137_440, "beat"],
      [169_440, "accent"],
    ]);
    expect(changed.mock.lastCall?.[0]).toMatchObject({ bar: 3, time: { frame: 180_000 } });
    expect(changed.mock.lastCall?.[0]).not.toHaveProperty("performed");
  } finally {
    player.dispose();
  }
});

test("plays repeated occurrences and observes a tempo change between click onsets in a one-shot", async () => {
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => {
    const bars = [
      { number: 1, start: 0, end: 96_000 },
      { number: 2, start: 96_000, end: 162_000 },
      { number: 1, start: 162_000, end: 210_000 },
    ];
    const receipt = integralPreview(call, bars, 1).practice;
    if (!receipt) throw new Error("Missing practice request.");
    const meter = { beats: 4, unit: 4 };
    return {
      session: call.session,
      revision: call.revision,
      rate: call.rate,
      bars,
      endFrame: 210_000,
      holds: [
        { part: "guitar", key: 64, velocity: 80, start: 0, end: 24_000 },
        { part: "guitar", key: 64, velocity: 80, start: 162_000, end: 174_000 },
      ],
      context: [
        { meter, cuts: [[0, "120"]] },
        {
          meter,
          cuts: [
            [96_000, "120"],
            [132_000, "240"],
          ],
        },
        { meter, cuts: [[162_000, "240"]] },
      ],
      practice: {
        ...receipt,
        // A 120-QPM first quarter, then half at 120 and half at 240, then two at 240.
        beats: [
          [0, 24_000, 48_000, 72_000],
          [96_000, 120_000, 138_000, 150_000],
          [162_000, 174_000, 186_000, 198_000],
        ],
      },
    };
  }, changed);
  try {
    await player.play("form", "0", 1, false, 100, "metronome");
    const output = context();
    const lead = 1_440;
    const beats = [0, 24_000, 48_000, 72_000, 96_000, 120_000, 138_000, 150_000, 162_000, 174_000, 186_000, 198_000];
    for (const frame of beats) {
      if (frame === 138_000) {
        await reach(output, lead + 131_999);
        expect(changed.mock.lastCall?.[0]?.performed?.quarterTempo).toBe("120");
        await reach(output, lead + 132_000);
        expect(changed.mock.lastCall?.[0]?.performed?.quarterTempo).toBe("240");
      }
      await reach(output, lead + frame);
      if (frame === 162_000) expect(changed.mock.lastCall?.[0]).toMatchObject({ bar: 1, progress: 0 });
    }
    await reach(output, lead + 209_999);
    expect(changed.mock.lastCall?.[0]?.phase).toBe("playing");
    await reach(output, lead + 210_000);
    expect(changed.mock.lastCall?.[0]?.phase).toBe("idle");
    expect(output.starts.filter(({ source }) => source.kind === "click").map(({ frame }) => frame - lead)).toEqual(
      beats,
    );
    expect(output.starts.filter(({ source }) => source.kind === "guitar").map(({ frame }) => frame - lead)).toEqual([
      0, 162_000,
    ]);
  } finally {
    player.dispose();
  }
});

function dense(call: PreviewCall, peak: number, short: boolean, later = false): Preview {
  const step = short ? 2 : 24_000;
  const end = 4 * step;
  const bars = [{ number: 1, start: 0, end }];
  const holds = Array.from({ length: peak }, () => ({
    part: "guitar",
    key: 64,
    velocity: 80,
    start: later ? end : 0,
    end: later ? end + step : step,
  }));
  if (later) {
    bars.push({ number: 2, start: end, end: 2 * end });
    holds.unshift({ part: "guitar", key: 64, velocity: 64, start: 0, end: step });
  }
  const receipt = integralPreview(call, bars, peak).practice;
  if (!receipt) throw new Error("Missing practice request.");
  return {
    session: call.session,
    revision: call.revision,
    rate: call.rate,
    bars,
    holds,
    endFrame: later ? 2 * end : end,
    practice: { ...receipt, beats: [[0, step, 2 * step, 3 * step]] },
  };
}

test.each([false, true])("count permits peak 64, metronome refuses it (peak outside selection %s)", async (later) => {
  for (const click of ["countIn", "both"] as const) {
    const changed = vi.fn<(state: PlaybackState) => void>();
    const player = new Player(async (call) => dense(call, 64, false, later), changed);
    try {
      await player.play("dense", "0", 1, true, 100, click);
      const output = context();
      if (click === "both") {
        expect(changed.mock.lastCall?.[0]).toMatchObject({
          phase: "error",
          message: expect.stringMatching(/64-voice/),
        });
        expect(output.gains).toHaveLength(0);
        continue;
      }
      for (const frame of [1_440, 25_440, 49_440, 73_440, 97_440]) await reach(output, frame);
      const starts = output.starts.filter(({ source }) => source.kind === "guitar");
      expect(starts).toHaveLength(later ? 1 : 64);
      expect(starts.every(({ frame }) => frame === 97_440)).toBe(true);
      expect(output.gains[0]?.gain.value).toBe(0.12 / Math.sqrt(64));
    } finally {
      player.dispose();
    }
  }
});

test("shares the 256-source queue with ticks and releases the two-frame clicks at their actual boundary", async () => {
  const player = new Player(
    async (call) => dense(call, 63, true),
    () => {},
  );
  try {
    await player.play("queue", "0", 1, true, 100, "metronome");
    const output = context();
    expect(output.sources).toHaveLength(256);
    expect(output.starts.filter(({ frame }) => frame === 1_440)).toHaveLength(64);
    expect(output.starts.filter(({ frame, source }) => frame === 1_440 && source.kind === "click")).toHaveLength(1);
    expect(output.starts.every(({ frame }, index) => frame >= (output.starts[index - 1]?.frame ?? 0))).toBe(true);
    for (const { source, frame } of output.starts.filter(({ source }) => source.kind === "click")) {
      expect(source.stop).toHaveBeenCalledExactlyOnceWith((frame + 2) / 48_000);
    }
    await reach(output, 1_448);
    const queued = output.sources.filter((source) => source.disconnect.mock.calls.length === 0);
    expect(queued).toHaveLength(256);
    expect(output.sources.length).toBeGreaterThan(256);
  } finally {
    player.dispose();
  }
  expect(context().sources.every((source) => source.disconnect.mock.calls.length === 1)).toBe(true);
  expect(context().close).toHaveBeenCalledOnce();
});

test.each(["countIn", "metronome"] as const)(
  "fails closed if the first %s attachment is one frame late",
  async (click) => {
    const changed = vi.fn<(state: PlaybackState) => void>();
    SilentContext.onGain = (output, gain) => {
      if (output.gains.length !== 1) return;
      gain.connect.mockImplementation((destination) => {
        if (destination !== output.destination) return;
        expect(gain.gain.value).toBe(0);
        output.currentTime = 1_441 / 48_000;
      });
    };
    const player = new Player(async (call) => duo(call), changed);
    await player.play("duo", "7", 1, true, 100, click);
    const output = context();
    expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "error", message: expect.stringMatching(/schedule/) });
    expect(output.gains[0]?.disconnect).toHaveBeenCalledOnce();
    expect(output.sources.length).toBeGreaterThan(0);
    expect(output.sources.every((source) => source.disconnect.mock.calls.length === 1)).toBe(true);
    expect(output.sources.every((source) => source.stop.mock.lastCall?.length === 0)).toBe(true);
    expect(output.close).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  },
);

function barrier<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const waiting = new Promise<T>((success, failure) => {
    resolve = success;
    reject = failure;
  });
  return { waiting, resolve, reject };
}

test.each(["timeout", "failure", "stop", "replace"] as const)(
  "cleans up a pending click request after %s",
  async (result) => {
    const submitted = barrier<PreviewCall>();
    const response = barrier<Preview>();
    const changed = vi.fn<(state: PlaybackState) => void>();
    const player = new Player((call) => {
      if (call.session === "new") return Promise.resolve(duo(call));
      submitted.resolve(call);
      return response.waiting;
    }, changed);
    try {
      const playing = player.play("old", "7", 1, true, 100, "both");
      const request = await submitted.waiting;
      const old = context();
      if (result === "timeout") await vi.advanceTimersByTimeAsync(5_000);
      if (result === "failure") response.reject(new Error("Preview preparation refused."));
      if (result === "stop") player.stop();
      if (result === "replace") await player.play("new", "7", 1, true);
      await playing;
      if (result !== "failure") response.resolve(fractionalTwoFour(request));
      await vi.advanceTimersByTimeAsync(100);
      expect(old.gains).toHaveLength(0);
      expect(old.sources).toHaveLength(0);
      expect(old.close).toHaveBeenCalledOnce();
      expect(old.onstatechange).toBeNull();
      expect(changed.mock.lastCall?.[0]?.phase).toBe(
        result === "replace" ? "playing" : result === "stop" ? "idle" : "error",
      );
      expect(vi.getTimerCount()).toBe(result === "replace" ? 1 : 0);
    } finally {
      player.dispose();
    }
  },
);

const reentrantCases = (["click", "guitar"] as const).flatMap((kind) =>
  (["start", "stop"] as const).flatMap((method) =>
    (["stop", "replace"] as const).map((action) => ({ kind, method, action })),
  ),
);
test.each(reentrantCases)(
  "reentrant $action during a $kind source $method retires it exactly once",
  async ({ kind, method, action }) => {
    const changed = vi.fn<(state: PlaybackState) => void>();
    const player = new Player(async (call) => duo(call), changed);
    let replacement: Promise<void> | undefined;
    let interrupted: SilentSource | undefined;
    SilentContext.onSource = (output, source) => {
      if (output !== SilentContext.opened[0] || source.kind !== kind || interrupted) return;
      const interrupt = () => {
        interrupted = source;
        if (action === "replace") replacement = player.play("new", "7", 1, true);
        else player.stop();
      };
      if (method === "start") {
        source.start.mockImplementation((time) => {
          interrupt();
          // A native start can complete after the reentrant callback returns.
          output.recordStart(source, time);
        });
      } else {
        source.stop.mockImplementation((time) => {
          if (time !== undefined) interrupt();
        });
      }
    };
    try {
      await player.play("old", "7", 1, true, 100, "both");
      const old = SilentContext.opened[0];
      if (!old) throw new Error("Missing first output.");
      if (kind === "guitar") {
        for (const frame of [1_440, 25_440, 49_440, 73_440, 97_439]) await reach(old, frame);
      }
      await replacement;
      expect(interrupted?.start).toHaveBeenCalledOnce();
      expect(interrupted?.stop.mock.calls.filter((args) => args.length === 0)).toEqual([[]]);
      expect(interrupted?.stop.mock.calls.filter((args) => args.length === 1)).toHaveLength(method === "stop" ? 1 : 0);
      expect(old.sources.at(-1)).toBe(interrupted);
      expect(old.sources.every((source) => source.disconnect.mock.calls.length === 1 && source.onended === null)).toBe(
        true,
      );
      expect(old.gains.every((gain) => gain.disconnect.mock.calls.length === 1)).toBe(true);
      expect(old.mixer.disconnect).toHaveBeenCalledOnce();
      expect(old.close).toHaveBeenCalledOnce();
      expect(old.onstatechange).toBeNull();
      expect(vi.getTimerCount()).toBe(action === "replace" ? 1 : 0);
      expect(changed.mock.lastCall?.[0]?.phase).toBe(action === "replace" ? "playing" : "idle");
      if (action === "replace") {
        expect(context()).not.toBe(old);
        expect(context().starts.map(({ frame }) => frame)).toEqual([1_440, 1_440]);
        expect(context().close).not.toHaveBeenCalled();
      }
    } finally {
      player.dispose();
    }
  },
);

test("a replacement from retirement takes precedence over the outer Stop callback", async () => {
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(async (call) => duo(call), changed);
  let replacement: Promise<void> | undefined;
  SilentContext.onSource = (output, source) => {
    if (output !== SilentContext.opened[0] || source.kind !== "click") return;
    source.stop.mockImplementation((time) => {
      if (time === undefined && !replacement) replacement = player.play("new", "7", 1, true);
    });
  };
  try {
    await player.play("old", "7", 1, true, 100, "both");
    const old = context();
    player.stop();
    expect(changed.mock.lastCall?.[0]?.phase).toBe("starting");
    await replacement;
    expect(changed.mock.lastCall?.[0]?.phase).toBe("playing");
    expect(old.sources[0]?.disconnect).toHaveBeenCalledOnce();
    expect(old.close).toHaveBeenCalledOnce();
    expect(context().close).not.toHaveBeenCalled();
  } finally {
    player.dispose();
  }
});

test.each(["construct", "interrupt", "queued"] as const)(
  "releases the click graph after %s during count",
  async (event) => {
    const changed = vi.fn<(state: PlaybackState) => void>();
    const player = new Player(async (call) => duo(call), changed);
    if (event === "construct") {
      SilentContext.onGain = (output) => {
        if (output.gains.length === 3) player.stop();
      };
    }
    await player.play("duo", "7", 1, true, 100, "both");
    const output = context();
    if (event === "interrupt") {
      await reach(output, 1_440);
      output.state = "suspended";
      output.onstatechange?.();
      expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "error" });
    }
    if (event === "queued") {
      for (const frame of [1_440, 25_440, 49_440, 73_440, 97_439]) await reach(output, frame);
      expect(changed.mock.lastCall?.[0]?.countBeat).toBe(4);
      expect(output.starts.filter(({ source }) => source.kind === "guitar").map(({ frame }) => frame)).toEqual([
        97_440, 97_440,
      ]);
      player.stop();
    }
    const sources = output.sources.length;
    expect(sources).toBe(event === "construct" ? 0 : event === "interrupt" ? 1 : 7);
    expect(output.sources.every((source) => source.disconnect.mock.calls.length === 1)).toBe(true);
    expect(output.gains.every((gain) => gain.disconnect.mock.calls.length === 1)).toBe(true);
    expect(output.close).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(2_000);
    expect(output.sources).toHaveLength(sources);
    expect(vi.getTimerCount()).toBe(0);
  },
);

test.each(clickFields)("rejects an envelope-level %s alongside a valid preview", async (field) => {
  const request = { session: "duo", revision: "7", rate: 48_000 };
  const fetchPreview = vi.fn(async () => new Response(JSON.stringify({ ok: duo(request), [field]: null })));
  vi.stubGlobal("fetch", fetchPreview);
  const prepare = connect().preview;
  if (!prepare) throw new Error("Missing browser preview.");
  await expect(prepare(request)).rejects.toThrow("invalid practice timing");
  expect(fetchPreview).toHaveBeenCalledOnce();
});

const retainedCases = [
  { scope: "legacy", click: undefined, mutation: "reply" },
  { scope: "legacy", click: undefined, mutation: "published state" },
  ...(["integral", "fractional"] as const).flatMap((scope) =>
    ([undefined, "both"] as const).flatMap((click) =>
      (["reply", "published state"] as const).map((mutation) => ({ scope, click, mutation })),
    ),
  ),
] as const;

function writeReply(target: object | undefined | null, key: PropertyKey, value: unknown): void {
  if (!target) throw new Error("Missing caller-owned reply data.");
  expect(Reflect.set(target, key, value)).toBe(true);
  expect(Reflect.get(target, key)).toBe(value);
}

function tryWriteState(target: object | undefined | null, key: PropertyKey, value: unknown): void {
  if (!target) throw new Error("Missing published position data.");
  Reflect.set(target, key, value);
}

test.each(retainedCases)(
  "$scope playback in $click mode retains its timeline after mutating $mutation",
  async ({ scope, click, mutation }) => {
    const changed = vi.fn<(state: PlaybackState) => void>();
    const fractional = scope === "fractional";
    const looping = scope !== "legacy";
    const firstBar = fractional ? 2 : 1;
    const percent = fractional ? 70 : looping ? 50 : 100;
    const tempo = fractional ? "791/10" : looping ? "60" : "120";
    const from = fractional ? 90_094 : 0;
    const beats = fractional
      ? [0, 36_409, 67_816, 102_102]
      : looping
        ? [0, 48_000, 96_000, 144_000]
        : [0, 24_000, 48_000, 72_000];
    const duration = fractional ? 136_388 : looping ? 192_000 : 96_000;
    const lead = 1_440;
    const score = lead + (click ? duration : 0);
    let response: Preview | undefined;
    const player = new Player(async (call) => {
      let plan = fractional ? stepped(call, steppedWire[1]) : duo(call);
      if (fractional && !click && plan.practice?.mode === "fractional") {
        const { click: _click, beats: _beats, phase, ...receipt } = plan.practice;
        const { beats: _phaseBeats, ...plainPhase } = phase;
        plan = { ...plan, practice: { ...receipt, phase: plainPhase } };
      }
      response = structuredClone(plan);
      return response;
    }, changed);
    try {
      await player.play("retained", "7", firstBar, looping, percent, click);
      if (!response) throw new Error("Missing reply.");
      const output = context();
      const onstatechange = output.onstatechange;
      const onended = output.sources[0]?.onended;
      const occurrence = fractional ? 1 : 0;
      const bar = response.bars[occurrence];
      const performed = response.context?.[occurrence];
      const anchors = response.cursor?.[occurrence];
      const hold = response.holds[0];
      if (click) expect(changed.mock.lastCall?.[0]?.countBeat).toBe(0);
      if (mutation === "reply") {
        writeReply(bar, "start", from + 1);
        writeReply(bar, "number", 9);
        writeReply(response.bars, occurrence, { number: 8, start: from + 2, end: from + 3 });
        writeReply(performed?.meter, "beats", 9);
        writeReply(performed?.cuts[0], 1, "invalid");
        writeReply(performed?.cuts, 0, [from + 1, "5"]);
        writeReply(anchors?.[0], 0, "12345");
        writeReply(anchors, 1, ["12346", from + 1, 0.1]);
        writeReply(hold, "key", 127);
        if (click) writeReply(response.practice?.beats?.[0], 1, from + 9);
        if (response.practice?.mode === "fractional") {
          writeReply(response.practice.phase.bars, 0, 0);
          writeReply(response.practice.phase.holds[0], 0, 0);
          writeReply(response.practice.phase.context?.[0], 0, 0);
          writeReply(response.practice.phase.cursor?.[0], 0, 0);
          if (click) writeReply(response.practice.phase.beats?.[0], 0, 0);
        }
      }
      if (click) {
        for (const beat of beats) await reach(output, lead + beat);
      }
      await reach(output, score);
      expect(changed.mock.lastCall?.[0]).toMatchObject({
        phase: "playing",
        bar: firstBar,
        progress: 0,
        performed: { meter: { beats: 4, unit: 4 }, quarterTempo: tempo },
        cursor: { occurrence, frame: from },
      });
      const first = changed.mock.lastCall?.[0];
      expect(first?.cursor?.anchors[0]).toEqual(["0", from, 0]);
      if (mutation === "published state") {
        tryWriteState(first, "bar", 9);
        tryWriteState(first?.performed?.meter, "beats", 9);
        tryWriteState(first?.performed, "quarterTempo", "invalid");
        tryWriteState(first?.cursor?.anchors[0], 0, "12345");
        tryWriteState(first?.cursor?.anchors, 1, ["12346", from + 1, 0.1]);
        tryWriteState(first?.cursor, "frame", 0);
        tryWriteState(first?.cursor?.timing, "endFrame", 0);
      }
      await reach(output, score + 2_400);
      expect(changed.mock.lastCall?.[0]).toMatchObject({
        phase: "playing",
        bar: firstBar,
        progress: 2_400 / duration,
        performed: { meter: { beats: 4, unit: 4 }, quarterTempo: tempo },
        cursor: { occurrence, frame: from + 2_400, timing: { endFrame: from + duration } },
      });
      expect(changed.mock.lastCall?.[0]?.cursor?.anchors[0]).toEqual(["0", from, 0]);
      expect(changed.mock.lastCall?.[0]?.cursor?.anchors[1]).toEqual(["1", from + (beats[1] ?? 0), 0.25]);
      expect(vi.getTimerCount()).toBe(1);

      for (const beat of beats.slice(1)) await reach(output, score + beat);
      await reach(output, score + duration);
      const guitarFrames = fractional ? beats.map((beat) => score + beat) : [score, score, score + (beats[1] ?? 0)];
      if (looping) {
        guitarFrames.push(score + duration);
        if (!fractional) guitarFrames.push(score + duration);
        expect(changed.mock.lastCall?.[0]).toMatchObject({
          phase: "playing",
          bar: firstBar,
          progress: 0,
          performed: { meter: { beats: 4, unit: 4 }, quarterTempo: tempo },
          cursor: { occurrence, frame: from },
        });
        expect(changed.mock.lastCall?.[0]?.cursor?.anchors[0]).toEqual(["0", from, 0]);
      }
      expect(output.starts.filter(({ source }) => source.kind === "guitar").map(({ frame }) => frame)).toEqual(
        guitarFrames,
      );
      expect(output.starts.filter(({ source }) => source.kind === "click").map(({ frame }) => frame)).toEqual(
        click ? [...beats.map((beat) => lead + beat), ...beats.map((beat) => score + beat), score + duration] : [],
      );
      const originalFirstPitch = fractional ? 261.6256 : 329.6276;
      expect(output.starts.find(({ source }) => source.kind === "guitar")?.source.frequency.value).toBeCloseTo(
        originalFirstPitch,
        4,
      );
      if (looping) player.stop();
      const updates = changed.mock.calls.length;
      onended?.();
      onstatechange?.();
      expect(changed.mock.calls).toHaveLength(updates);
      expect(changed.mock.lastCall?.[0]?.phase).toBe("idle");
      expect(
        output.sources.every((source) => source.disconnect.mock.calls.length === 1 && source.onended === null),
      ).toBe(true);
      expect(output.gains.every((gain) => gain.disconnect.mock.calls.length === 1)).toBe(true);
      expect(output.mixer.disconnect).toHaveBeenCalledOnce();
      expect(output.close).toHaveBeenCalledOnce();
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      player.dispose();
    }
  },
);
