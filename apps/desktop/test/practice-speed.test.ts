import { afterEach, expect, test, vi } from "vitest";
import { type PlaybackState, Player, type Preview, type PreviewCall } from "../src/playback/player.ts";
import { PreviewClock } from "../src/playback/preview-clock.ts";

class SilentContext {
  static current: SilentContext;
  static rate = 48_000;
  static onGain: (() => void) | undefined;
  static onOscillator: ((source: number, output: SilentContext) => void) | undefined;
  static onClockRead: ((read: number, output: SilentContext) => void) | undefined;
  static onDestination: ((output: SilentContext) => void) | undefined;

  readonly sampleRate = SilentContext.rate;
  readonly destination = {};
  readonly mixer = { connect: vi.fn(), disconnect: vi.fn() };
  readonly starts: { frame: number; frequency: number }[] = [];
  readonly ends: number[] = [];
  readonly strokes: number[] = [];
  readonly strokeEnds: number[] = [];
  readonly destinationConnections: number[][] = [];
  readonly destinationGains: number[] = [];
  readonly masterRamps: number[][] = [];
  destinationAttached = false;
  clockReads = 0;
  readonly retiredSources: number[] = [];
  private sources = 0;
  gains = 0;
  masterGain = 0;
  private outputTime = 0;
  private automatedGain: number | undefined;
  state = "suspended";
  onstatechange: (() => void) | null = null;

  constructor() {
    SilentContext.current = this;
  }

  get currentTime() {
    this.clockReads += 1;
    SilentContext.onClockRead?.(this.clockReads, this);
    return this.outputTime;
  }

  set currentTime(time: number) {
    this.outputTime = time;
  }

  get effectiveMasterGain() {
    return this.automatedGain ?? this.masterGain;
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
    SilentContext.onGain?.();
    const master = this.gains === 0;
    const node = {
      connect: vi.fn((output: object) => {
        if (output !== this.destination) return;
        this.destinationConnections.push(this.starts.map(({ frame }) => frame));
        this.destinationGains.push(this.effectiveMasterGain);
        // Model a native connect that can finish attaching after a reentrant callback.
        try {
          SilentContext.onDestination?.(this);
        } finally {
          this.destinationAttached = true;
        }
      }),
      disconnect: vi.fn(() => {
        if (master) this.destinationAttached = false;
      }),
      gain: {
        value: 0,
        cancelScheduledValues: vi.fn(),
        setValueAtTime: vi.fn(),
        linearRampToValueAtTime: vi.fn(),
        exponentialRampToValueAtTime: vi.fn(),
      },
    };
    this.gains += 1;
    if (this.gains === 1) {
      const field = node.gain;
      field.cancelScheduledValues.mockImplementation(() => {
        this.automatedGain = undefined;
      });
      field.setValueAtTime.mockImplementation((value: number) => {
        this.automatedGain = value;
      });
      field.linearRampToValueAtTime.mockImplementation((value: number, time: number) => {
        this.masterRamps.push([value, time]);
      });
      Object.defineProperty(field, "value", {
        set: (value: number) => {
          this.masterGain = value;
        },
      });
    }
    return node;
  }

  createBuffer(_channels: number, frames: number) {
    return { getChannelData: () => new Float32Array(frames) };
  }

  createBufferSource() {
    return {
      buffer: null,
      connect: vi.fn(),
      disconnect: vi.fn(),
      start: (seconds: number) => this.strokes.push(Math.round(seconds * this.sampleRate)),
      stop: (seconds?: number) => {
        if (seconds !== undefined) this.strokeEnds.push(Math.round(seconds * this.sampleRate));
      },
    };
  }

  createOscillator() {
    const source = ++this.sources;
    SilentContext.onOscillator?.(source, this);
    const frequency = { value: 0 };
    return {
      frequency,
      connect: vi.fn(),
      disconnect: vi.fn(),
      start: (seconds: number) => {
        this.starts.push({ frame: Math.round(seconds * this.sampleRate), frequency: frequency.value });
      },
      stop: (seconds?: number) => {
        if (seconds !== undefined) this.ends.push(Math.round(seconds * this.sampleRate));
        else this.retiredSources.push(source);
      },
    };
  }
}

function silentOutput(rate: number) {
  SilentContext.rate = rate;
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", SilentContext);
}

async function reach(frame: number) {
  const output = SilentContext.current;
  output.currentTime = frame / output.sampleRate;
  await vi.advanceTimersByTimeAsync(20);
}

afterEach(() => {
  SilentContext.onGain = undefined;
  SilentContext.onOscillator = undefined;
  SilentContext.onClockRead = undefined;
  SilentContext.onDestination = undefined;
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

// The wire rows and endpoint controls are from half-up rounding of exact
// quarter durations, including the three quarters at 137 before the loop.
const steps = [
  {
    rate: 44_100,
    speed: 70,
    period: [125306, 4282, 14803],
    frames: [82774, 116225, 145080, 176580, 208080],
    tokens: [3295, 8142, 7577, 7577, 7577],
    wraps: [0, 125306, 250612, 375919, 12530629],
    cuts: [409370, 438225],
  },
  {
    rate: 48_000,
    speed: 70,
    period: [136387, 82673, 103621],
    frames: [90094, 126503, 157910, 192196, 226482],
    tokens: [36035, 99046, 74299, 44693, 15087],
    wraps: [0, 136388, 272775, 409163, 13638780],
    cuts: [445573, 476980],
  },
  {
    rate: 44_117,
    speed: 70,
    period: [125354, 61476, 103621],
    frames: [82806, 116270, 145136, 176648, 208160],
    tokens: [13560, 36616, 45430, 60233, 75036],
    wraps: [0, 125354, 250709, 376063, 12535459],
    cuts: [409528, 438394],
  },
  {
    rate: 44_100,
    speed: 100,
    period: [87714, 5958, 14803],
    frames: [57942, 81358, 101556, 123606, 145656],
    tokens: [1566, 518, 7524, 7524, 7524],
    wraps: [0, 87714, 175428, 263143, 8771440],
    cuts: [286559, 306757],
  },
  {
    rate: 48_000,
    speed: 100,
    period: [95471, 6787, 14803],
    frames: [63066, 88552, 110537, 134537, 158537],
    tokens: [2863, 13605, 9650, 9650, 9650],
    wraps: [0, 95471, 190943, 286414, 9547146],
    cuts: [311901, 333886],
  },
] as const;

function stepped(call: PreviewCall, step: (typeof steps)[number]): Preview {
  const [whole, increment, denominator] = step.period;
  const [from, cut1, cut2, , to] = step.frames;
  const [z0, z1, z2, , zEnd] = step.tokens;
  const meter = { beats: 4, unit: 4 };
  return {
    session: call.session,
    revision: call.revision,
    rate: call.rate,
    endFrame: to,
    holds: [{ part: "guitar", key: 64, velocity: 80, start: from, end: cut1 }],
    bars: [
      { number: 1, start: 0, end: from },
      { number: 2, start: from, end: to },
    ],
    context: [
      { meter, cuts: [[0, "137"]] },
      {
        meter,
        cuts: [
          [from, "113"],
          [cut1, "131"],
          [cut2, "120"],
        ],
      },
    ] as const,
    cursor: [
      [
        ["0", 0, 0],
        ["3", from, 1],
      ],
      [
        ["0", from, 0],
        ["1", cut1, 0.25],
        ["2", cut2, 0.5],
        ["4", to, 1],
      ],
    ] as const,
    practice: {
      percent: step.speed,
      startBar: 2,
      throughBar: 2,
      first: 1,
      last: 1,
      peak: 1,
      mode: "fractional" as const,
      phase: {
        whole,
        increment,
        denominator,
        bars: [z0, zEnd],
        holds: [[z0, z1]],
        context: [[z0, z1, z2]],
        cursor: [[z0, z1, z2, zEnd]],
      },
    },
  };
}

test.each(steps)("the $speed% stepped exercise at $rate Hz stays exact through 100 wraps", async (step) => {
  silentOutput(step.rate);
  let position: PlaybackState | undefined;
  const player = new Player(
    async (call) => stepped(call, step),
    (state) => {
      position = state;
    },
  );
  try {
    await player.play("guitar", "1", 2, true, step.speed);
    const output = SilentContext.current;
    const lead = Math.ceil(step.rate * 0.03);
    const [whole, increment, denominator] = step.period;
    const z0 = step.tokens[0];
    const expected = (pass: number) => pass * whole + Math.floor((pass * increment + z0) / denominator);
    expect([0, 1, 2, 3, 100].map(expected)).toEqual(step.wraps);
    for (let pass = 1; pass <= 100; pass += 1) {
      const first = lead + expected(pass);
      if (pass === 4) {
        for (const [cut, tempo] of [
          [step.cuts[0], step.speed === 70 ? "917/10" : "131"],
          [step.cuts[1], step.speed === 70 ? "84" : "120"],
        ] as const) {
          await reach(lead + cut - 1);
          expect(position?.performed?.quarterTempo).not.toBe(tempo);
          await reach(lead + cut);
          expect(position?.performed?.quarterTempo).toBe(tempo);
          expect(position?.cursor?.anchors.some((anchor) => anchor[1] === position?.cursor?.frame)).toBe(true);
        }
      }
      await reach(first - 1);
      expect(position?.bar).toBe(2);
      expect(position?.progress).toBeGreaterThan(0.99);
      await reach(first);
      expect(position?.progress).toBe(0);
    }
    expect(output.starts.map(({ frame }) => frame - lead)).toEqual(
      Array.from({ length: 101 }, (_, pass) => expected(pass)),
    );
    expect(output.starts[0]?.frequency).toBeCloseTo(329.6276, 4);
    expect(output.ends[3]).toBe(lead + step.cuts[0]);
  } finally {
    player.dispose();
  }
});

function shortFractional(call: PreviewCall): Preview {
  return {
    session: call.session,
    revision: call.revision,
    rate: call.rate,
    endFrame: 8,
    bars: [
      { number: 1, start: 0, end: 3 },
      { number: 2, start: 3, end: 8 },
    ],
    holds: [
      { part: "inside", key: 64, velocity: 80, start: 0, end: 2 },
      { part: "outside", key: 70, velocity: 80, start: 3, end: 5 },
    ],
    context: [
      {
        meter: { beats: 4, unit: 4 },
        cuts: [
          [0, "120"],
          [2, "240"],
        ],
      },
      { meter: null, cuts: [[3, "240"]] },
    ],
    cursor: [
      [
        ["0", 0, 0],
        ["4", 3, 1],
      ],
      [
        ["0", 3, 0],
        ["4", 8, 1],
      ],
    ],
    practice: {
      percent: 70,
      startBar: 1,
      throughBar: 1,
      first: 0,
      last: 0,
      peak: 1,
      mode: "fractional",
      phase: {
        whole: 3,
        increment: 1,
        denominator: 5,
        bars: [2, 3],
        holds: [
          [2, 3],
          [4, 2],
        ],
        context: [[2, 3]],
        cursor: [[2, 3]],
      },
    },
  };
}

test("clips a hold after the actual seam even though the start shares the seam's rounded frame", async () => {
  silentOutput(48_000);
  const player = new Player(
    async (call) => shortFractional(call),
    () => {},
  );
  try {
    await player.play("s", "1", 1, true, 70);
    const output = SilentContext.current;
    expect(output.starts.slice(0, 6).map(({ frame }) => frame)).toEqual([1440, 1443, 1446, 1450, 1453, 1456]);
    expect(output.starts).toHaveLength(256);
    expect(output.starts.every(({ frequency }) => Math.abs(frequency - 329.6276) < 0.0001)).toBe(true);
    expect(output.ends.slice(0, 6)).toEqual([1442, 1445, 1449, 1452, 1455, 1458]);
    expect(output.gains).toBe(259);
    expect(output.masterGain).toBe(0.12);
  } finally {
    player.dispose();
  }
});

const corruptions: readonly [description: string, fault: (plan: Preview, receipt: object, phase: object) => unknown][] =
  [
    ["missing receipt", (plan) => ({ ...plan, practice: undefined })],
    ["unexpected session", (plan) => ({ ...plan, session: "other" })],
    ["unexpected revision", (plan) => ({ ...plan, revision: "10" })],
    ["unexpected rate", (plan) => ({ ...plan, rate: 44_100 })],
    ["wrong ratio", (plan, receipt) => ({ ...plan, practice: { ...receipt, percent: 80 } })],
    ["wrong start", (plan, receipt) => ({ ...plan, practice: { ...receipt, startBar: 2 } })],
    ["wrong through", (plan, receipt) => ({ ...plan, practice: { ...receipt, throughBar: null } })],
    ["wrong resolved occurrence", (plan, receipt) => ({ ...plan, practice: { ...receipt, first: 1 } })],
    ["wrong resolved end", (plan, receipt) => ({ ...plan, practice: { ...receipt, last: 1 } })],
    ["unknown mode", (plan, receipt) => ({ ...plan, practice: { ...receipt, mode: "exact" } })],
    ["scope without phase", (plan, receipt) => ({ ...plan, practice: { ...receipt, phase: undefined } })],
    ["phase at the plan root", (plan, _receipt, phase) => ({ ...plan, phase })],
    ["phase in integral mode", (plan, receipt) => ({ ...plan, practice: { ...receipt, mode: "integral" } })],
    [
      "null phase on nonscoped mode",
      (plan, receipt) => ({ ...plan, practice: { ...receipt, mode: "integral", phase: null } }),
    ],
    ["zero peak", (plan, receipt) => ({ ...plan, practice: { ...receipt, peak: 0 } })],
    ["excess peak", (plan, receipt) => ({ ...plan, practice: { ...receipt, peak: 65 } })],
    ["bad period", (plan, receipt, phase) => ({ ...plan, practice: { ...receipt, phase: { ...phase, whole: 2 } } })],
    [
      "noncoprime period",
      (plan) => {
        const practice = plan.practice;
        if (practice?.mode !== "fractional") throw new Error("Missing test fixture phase.");
        const twice = (token: number) => token * 2;
        return {
          ...plan,
          practice: {
            ...practice,
            phase: {
              whole: practice.phase.whole,
              increment: practice.phase.increment * 2,
              denominator: practice.phase.denominator * 2,
              bars: practice.phase.bars.map(twice),
              holds: practice.phase.holds.map(([start, end]) => [twice(start), twice(end)]),
              context: practice.phase.context?.map((row) => row.map(twice)),
              cursor: practice.phase.cursor?.map((row) => row.map(twice)),
            },
          },
        };
      },
    ],
    [
      "unsafe division",
      (plan, receipt, phase) => ({ ...plan, practice: { ...receipt, phase: { ...phase, denominator: 2 ** 53 } } }),
    ],
    [
      "noncanonical seam",
      (plan, receipt, phase) => ({ ...plan, practice: { ...receipt, phase: { ...phase, bars: [2, 2] } } }),
    ],
    [
      "missing bar token",
      (plan, receipt, phase) => ({ ...plan, practice: { ...receipt, phase: { ...phase, bars: [2] } } }),
    ],
    [
      "missing hold token",
      (plan, receipt, phase) => ({ ...plan, practice: { ...receipt, phase: { ...phase, holds: [[2], [4, 2]] } } }),
    ],
    [
      "bad hold token",
      (plan, receipt, phase) => ({
        ...plan,
        practice: {
          ...receipt,
          phase: {
            ...phase,
            holds: [
              [2, -1],
              [4, 2],
            ],
          },
        },
      }),
    ],
    ["missing holds", (plan) => ({ ...plan, holds: null })],
    ["empty full score", (plan) => ({ ...plan, holds: [] })],
    ["zero-width bar", (plan) => ({ ...plan, bars: [{ number: 1, start: 0, end: 0 }] })],
    [
      "out-of-score route",
      (plan) => ({ ...plan, holds: [{ ...plan.holds[0], part: "another track" }, plan.holds[1]] }),
    ],
    ["invalid velocity", (plan) => ({ ...plan, holds: [{ ...plan.holds[0], velocity: 400 }, plan.holds[1]] })],
    ["one-frame rounded clip", (plan) => ({ ...plan, holds: [{ ...plan.holds[0], end: 1 }, plan.holds[1]] })],
    ["empty rounded clip", (plan) => ({ ...plan, holds: [plan.holds[1]] })],
    ["collapsed unselected hold", (plan) => ({ ...plan, holds: [plan.holds[0], { ...plan.holds[1], end: 3 }] })],
  ];

test.each(corruptions)("rejects %s before graph construction", async (_description, fault) => {
  silentOutput(48_000);
  const changed = vi.fn();
  const player = new Player(async (call) => {
    const plan = shortFractional(call);
    const receipt = plan.practice;
    if (receipt?.mode !== "fractional") throw new Error("Missing test fixture phase.");
    return fault(plan, receipt, receipt.phase) as Preview;
  }, changed);
  await player.play("s", "1", 1, true, 70);
  const output = SilentContext.current;
  expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "error", bar: null });
  expect(output.gains).toBe(0);
  expect(output.starts).toEqual([]);
  expect(output.close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);
  player.dispose();
});

test.each(["integral", "compatibility"] as const)("checks the full peak for %s mode", async (mode) => {
  silentOutput(48_000);
  for (const peak of [64, 1]) {
    const changed = vi.fn();
    const player = new Player(
      async (call) => ({
        ...shortFractional(call),
        practice: { percent: 100, startBar: 1, throughBar: 1, first: 0, last: 0, peak, mode },
      }),
      changed,
    );
    await player.play("s", "1", 1, true);
    const output = SilentContext.current;
    if (peak === 64) {
      expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "error" });
      expect(output.gains).toBe(0);
    } else {
      expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", bar: 1 });
      expect(changed.mock.lastCall?.[0].compatibility).toBe(mode === "compatibility" ? true : undefined);
      expect(output.starts.slice(0, 4).map(({ frame }) => frame)).toEqual([1440, 1443, 1446, 1449]);
    }
    player.dispose();
  }
});

test.each([70, 100] as const)("admits an otherwise valid compatibility reply only at 100%% (%i)", async (percent) => {
  silentOutput(48_000);
  const changed = vi.fn();
  const player = new Player(
    async (call) => ({
      ...shortFractional(call),
      practice: { percent, startBar: 1, throughBar: 1, first: 0, last: 0, peak: 1, mode: "compatibility" },
    }),
    changed,
  );
  try {
    await player.play("s", "1", 1, true, percent);
    if (percent === 70) {
      expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "error", bar: null });
      expect(SilentContext.current.gains).toBe(0);
      expect(SilentContext.current.starts).toEqual([]);
      expect(SilentContext.current.close).toHaveBeenCalledOnce();
    } else {
      expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", compatibility: true });
      expect(SilentContext.current.starts[0]?.frame).toBe(1440);
    }
  } finally {
    player.dispose();
  }
});

test.each(["context", "cursor"] as const)("drops only the %s projection when its phase is damaged", async (map) => {
  silentOutput(48_000);
  const changed = vi.fn();
  const step = steps[1];
  const player = new Player(async (call) => {
    const plan = stepped(call, step);
    const receipt = plan.practice;
    if (receipt?.mode !== "fractional") throw new Error("Missing test fixture phase.");
    return { ...plan, practice: { ...receipt, phase: { ...receipt.phase, [map]: [[0, 1]] } } };
  }, changed);
  await player.play("s", "1", 2, true, 70);
  await reach(1440);
  const state = changed.mock.lastCall?.[0] as PlaybackState;
  expect(state.phase).toBe("playing");
  expect(state.cursor === undefined).toBe(map === "cursor");
  expect(state.performed === undefined).toBe(map === "context");
  if (map === "cursor") expect(state.time).toEqual({ frame: 90094, rate: 48_000, endFrame: 226482 });
  expect(SilentContext.current.starts).toHaveLength(1);
  player.dispose();
});

test.each([25, 50, 60, 70, 80, 90, 100] as const)(
  "uses %s%% on the first occurrence and plays all trailing silence",
  async (speed) => {
    const rate = 48_000;
    silentOutput(rate);
    const changed = vi.fn();
    const firstBar = Math.round((2 * rate * 100) / speed);
    const quarter = Math.round((rate * 50) / speed);
    const prepare = vi.fn(
      async (call: PreviewCall): Promise<Preview> => ({
        session: call.session,
        revision: call.revision,
        rate: call.rate,
        endFrame: firstBar * 3,
        bars: [3, 2, 3].map((number, index) => ({ number, start: firstBar * index, end: firstBar * (index + 1) })),
        holds: [{ part: "guitar", key: 64, velocity: 80, start: 0, end: quarter }],
        ...(speed === 100
          ? {}
          : {
              practice: { percent: speed, startBar: 3, throughBar: null, first: 0, last: 2, peak: 1, mode: "integral" },
            }),
      }),
    );
    const player = new Player(prepare, changed);
    await player.play("s", "1", 3, false, speed);
    expect(prepare).toHaveBeenCalledExactlyOnceWith({
      session: "s",
      revision: "1",
      rate,
      ...(speed === 100 ? {} : { practice: { percent: speed, startBar: 3, throughBar: null } }),
    });
    const output = SilentContext.current;
    expect(output.starts[0]?.frame).toBe(1440);
    expect(output.ends).toEqual([1440 + quarter]);
    await reach(1440 + firstBar);
    expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", bar: 2, progress: 0 });
    await reach(1440 + 2 * firstBar);
    expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", bar: 3, progress: 0 });
    await reach(1439 + 3 * firstBar);
    expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "playing", bar: 3 });
    await reach(1440 + 3 * firstBar);
    expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "idle", bar: null });
    player.dispose();
  },
);

test.each(["validation", "graph"] as const)(
  "refuses a whole-start deadline overrun in synchronous %s",
  async (stage) => {
    silentOutput(48_000);
    let now = 0;
    vi.spyOn(performance, "now").mockImplementation(() => now);
    const changed = vi.fn();
    const player = new Player(async (call) => {
      const plan = shortFractional(call);
      if (stage === "graph") {
        SilentContext.onGain = () => {
          now = 5000;
        };
        return plan;
      }
      return {
        ...plan,
        get bars() {
          now = 5000;
          return plan.bars;
        },
      };
    }, changed);
    await player.play("s", "1", 1, true, 70);
    const output = SilentContext.current;
    expect(changed.mock.lastCall?.[0]).toMatchObject({
      phase: "error",
      message: "Audio preview did not start in time.",
    });
    expect(changed.mock.calls.every(([state]) => state.phase !== "playing")).toBe(true);
    expect(output.starts).toEqual([]);
    expect(output.close).toHaveBeenCalledOnce();
    if (stage === "validation") expect(output.gains).toBe(0);
    else expect(output.mixer.disconnect).toHaveBeenCalledOnce();
    player.dispose();
  },
);

test("locates a very late phase with a denominator beyond 32 bits and rejects unsafe sample clocks", () => {
  const whole = 2;
  const denominator = 9_007_199_254_740_990;
  const increment = 4_503_599_627_370_493;
  const firstToken = 8_307_199_254_740_965;
  const clock = new PreviewClock(3, { whole, increment, denominator, firstToken });
  const pass = 3_000_000_000_000_001;
  const exact = (index: number) =>
    Number(
      BigInt(index) * 2n + (BigInt(index) * 4_503_599_627_370_493n + 8_307_199_254_740_965n) / 9_007_199_254_740_990n,
    );
  expect(clock.atElapsed(exact(pass) - 1).index).toBe(pass - 1);
  expect(clock.atElapsed(exact(pass)).index).toBe(pass);
  expect(clock.atElapsed(exact(pass + 1) - 1).start).toBe(exact(pass));
  expect(clock.atElapsed(exact(pass + 1)).index).toBe(pass + 1);
  for (const bad of [NaN, Infinity, -1, 0.1, 2 ** 53]) expect(() => clock.atElapsed(bad)).toThrow(/clock range/);
  expect(() => clock.atPass(Number.MAX_SAFE_INTEGER)).toThrow(/clock range/);
});

test("signals a missed attack after a long fractional jump", async () => {
  silentOutput(48_000);
  const changed = vi.fn();
  const player = new Player(async (call) => stepped(call, steps[1]), changed);
  await player.play("s", "1", 2, true, 70);
  const output = SilentContext.current;
  expect(output.starts).toHaveLength(1);
  await reach(2 ** 44);
  expect(changed.mock.lastCall?.[0]).toMatchObject({
    phase: "error",
    message: "MIDI preview could not schedule audio in time.",
  });
  expect(output.starts).toHaveLength(1);
  expect(output.close).toHaveBeenCalledOnce();
  player.dispose();
});

test("uses a reported later-pass peak only when it covers the compact overlap", async () => {
  silentOutput(48_000);
  for (const peak of [1, 2]) {
    const changed = vi.fn();
    const player = new Player(
      async (call): Promise<Preview> => ({
        session: call.session,
        revision: call.revision,
        rate: call.rate,
        endFrame: 8,
        bars: [{ number: 1, start: 0, end: 8 }],
        holds: [
          { part: "guitar", key: 64, velocity: 80, start: 0, end: 3 },
          { part: "guitar", key: 65, velocity: 80, start: 3, end: 6 },
        ],
        practice: {
          percent: 70,
          startBar: 1,
          throughBar: 1,
          first: 0,
          last: 0,
          peak,
          mode: "fractional",
          phase: {
            whole: 8,
            increment: 1,
            denominator: 5,
            bars: [2, 3],
            holds: [
              [2, 4],
              [1, 1],
            ],
          },
        },
      }),
      changed,
    );
    await player.play("s", "1", 1, true, 70);
    const output = SilentContext.current;
    if (peak === 1) {
      expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "error" });
      expect(output.gains).toBe(0);
    } else {
      expect(output.masterGain).toBeCloseTo(0.12 / Math.sqrt(2));
      expect(output.starts.slice(0, 4).map(({ frame }) => frame)).toEqual([1440, 1443, 1448, 1451]);
      expect(output.ends.slice(0, 4)).toEqual([1443, 1446, 1452, 1454]);
    }
    player.dispose();
  }
});

test.each([false, true])("checks same-frame attack ordering when inverted is %s", async (inverted) => {
  silentOutput(48_000);
  const changed = vi.fn();
  const player = new Player(
    async (call): Promise<Preview> => ({
      session: call.session,
      revision: call.revision,
      rate: call.rate,
      endFrame: 8,
      bars: [{ number: 1, start: 0, end: 8 }],
      holds: [
        { part: "guitar", key: 64, velocity: 80, start: 1, end: 4 },
        { part: "guitar", key: 65, velocity: 80, start: 1, end: 4 },
      ],
      practice: {
        percent: 70,
        startBar: 1,
        throughBar: 1,
        first: 0,
        last: 0,
        peak: 2,
        mode: "fractional",
        phase: {
          whole: 8,
          increment: 1,
          denominator: 5,
          bars: [2, 3],
          holds: inverted
            ? [
                [3, 3],
                [2, 2],
              ]
            : [
                [2, 2],
                [3, 3],
              ],
        },
      },
    }),
    changed,
  );
  await player.play("s", "1", 1, true, 70);
  const output = SilentContext.current;
  if (inverted) {
    expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "error" });
    expect(output.gains).toBe(0);
  } else {
    expect(output.starts.slice(0, 4).map(({ frame }) => frame)).toEqual([1441, 1441, 1449, 1449]);
    expect(output.starts.slice(4, 6).map(({ frame }) => frame)).toEqual([1457, 1458]);
    expect(output.starts[4]?.frequency).toBeLessThan(output.starts[5]?.frequency ?? 0);
  }
  player.dispose();
});

test.each(["context", "cursor"] as const)(
  "a later-phase %s collision leaves the other map and sound intact",
  async (map) => {
    silentOutput(48_000);
    const changed = vi.fn();
    const player = new Player(
      async (call): Promise<Preview> => ({
        session: call.session,
        revision: call.revision,
        rate: call.rate,
        endFrame: 4,
        bars: [{ number: 1, start: 0, end: 4 }],
        holds: [{ part: "guitar", key: 64, velocity: 80, start: 0, end: 3 }],
        context: [
          {
            meter: null,
            cuts: [
              [0, "120"],
              [1, "90"],
            ],
          },
        ],
        cursor: [
          [
            ["0", 0, 0],
            ["1", 1, 0.25],
            ["4", 4, 1],
          ],
        ],
        practice: {
          percent: 70,
          startBar: 1,
          throughBar: 1,
          first: 0,
          last: 0,
          peak: 1,
          mode: "fractional",
          phase: {
            whole: 3,
            increment: 4,
            denominator: 5,
            bars: [4, 3],
            holds: [[4, 1]],
            context: [[4, map === "context" ? 0 : 4]],
            cursor: [[4, map === "cursor" ? 0 : 4, 3]],
          },
        },
      }),
      changed,
    );
    await player.play("s", "1", 1, true, 70);
    await reach(1440);
    const state = changed.mock.lastCall?.[0] as PlaybackState;
    expect(state.phase).toBe("playing");
    expect(state.performed === undefined).toBe(map === "context");
    expect(state.cursor === undefined).toBe(map === "cursor");
    expect(SilentContext.current.starts.length).toBeGreaterThan(0);
    player.dispose();
  },
);

test.each([false, true])(
  "measures a clipped Dead cap from the original attack when malformed is %s",
  async (malformed) => {
    silentOutput(48_000);
    const changed = vi.fn();
    const player = new Player(
      async (call): Promise<Preview> => ({
        session: call.session,
        revision: call.revision,
        rate: call.rate,
        endFrame: 13_000,
        bars: [
          { number: 1, start: 0, end: 3000 },
          { number: 2, start: 3000, end: 13_000 },
        ],
        holds: [
          { part: "guitar", key: 64, velocity: 80, start: 1000, end: 3880, dead: true },
          { part: "guitar", key: 65, velocity: 80, start: 3000, end: 4000 },
        ],
        practice: {
          percent: 70,
          startBar: 2,
          throughBar: 2,
          first: 1,
          last: 1,
          peak: 2,
          mode: "fractional",
          phase: {
            whole: 10_000,
            increment: 1,
            denominator: 5,
            bars: [2, 3],
            holds: [
              [2, malformed ? 3 : 2],
              [2, 2],
            ],
          },
        },
      }),
      changed,
    );
    await player.play("s", "1", 2, true, 70);
    const output = SilentContext.current;
    if (malformed) {
      expect(changed.mock.lastCall?.[0]).toMatchObject({ phase: "error" });
      expect(output.gains).toBe(0);
    } else {
      expect(output.strokes).toEqual([1440]);
      expect(output.strokeEnds).toEqual([2320]);
      await reach(10_000);
      await reach(11_440);
      expect(output.strokes).toEqual([1440, 11_440, 21_440]);
      expect(output.strokeEnds).toEqual([2320, 12_320, 22_320]);
      expect(output.starts.map(({ frame }) => frame)).toEqual([1440, 11_440, 21_440]);
      expect(output.ends).toEqual([2440, 12_440, 22_440]);
    }
    player.dispose();
  },
);

test.each([
  {
    fault: "missed attack",
    message: "MIDI preview could not schedule audio in time.",
    wall: 140,
    recorded: [1440, 3840],
  },
  { fault: "deadline", message: "Audio preview did not start in time.", wall: 5030, recorded: [1440] },
  { fault: "node failure", message: "Second voice failed.", wall: 140, recorded: [1440] },
  { fault: "interruption", message: "Audio output was interrupted.", wall: 140, recorded: [1440] },
])(
  "rejects initial $fault with zero destination connections and can play again",
  async ({ fault, message, wall, recorded }) => {
    silentOutput(48_000);
    let now = 0;
    vi.spyOn(performance, "now").mockImplementation(() => now);
    const changed = vi.fn();
    const player = new Player(async (call) => {
      now = fault === "deadline" ? 4990 : 100;
      return twoAttacks(call);
    }, changed);
    SilentContext.onOscillator = (source, output) => {
      if (source !== 2) return;
      now = wall;
      output.currentTime = 0.04;
      if (fault === "node failure") throw new Error("Second voice failed.");
      if (fault === "interruption") {
        output.state = "interrupted";
        output.onstatechange?.();
      }
    };

    try {
      await player.play("s", "1", 1, false);
      const refused = SilentContext.current;
      expect(changed.mock.calls.map(([state]) => state.phase)).toEqual(["starting", "error"]);
      expect(changed.mock.lastCall?.[0].message).toBe(message);
      expect(refused.starts.map(({ frame }) => frame)).toEqual(recorded);
      expect(refused.destinationConnections).toEqual([]);
      expect(refused.retiredSources).toEqual(recorded.map((_, index) => index + 1));
      expect(refused.close).toHaveBeenCalledOnce();
      expect(refused.mixer.disconnect).toHaveBeenCalledOnce();

      now = 0;
      SilentContext.onOscillator = undefined;
      await player.play("s", "1", 1, false);
      expect(changed.mock.lastCall?.[0].phase).toBe("playing");
      const recovered = SilentContext.current;
      expect(recovered.destinationConnections).toEqual([[1440, 3840]]);
      await reach(1000);
      expect(recovered.destinationConnections).toEqual([[1440, 3840]]);
    } finally {
      player.dispose();
    }
  },
);

function twoAttacks(call: PreviewCall, opening = 0, second = 2400): Preview {
  return {
    session: call.session,
    revision: call.revision,
    rate: call.rate,
    endFrame: 10_000,
    bars: [{ number: 1, start: 0, end: 10_000 }],
    holds: [
      { part: "guitar", key: 64, velocity: 80, start: opening, end: opening + 4000 },
      { part: "guitar", key: 67, velocity: 80, start: second, end: second + 4000 },
    ],
  };
}

test("an opening rest can outlast the lead without missing its first attack", async () => {
  silentOutput(48_000);
  const changed = vi.fn();
  const player = new Player(async (call) => twoAttacks(call, 2400, 2880), changed);
  SilentContext.onOscillator = (source, output) => {
    if (source === 2) output.currentTime = 0.04;
  };
  try {
    await player.play("s", "1", 1, false);
    expect(changed.mock.lastCall?.[0].phase).toBe("playing");
    expect(SilentContext.current.destinationConnections).toEqual([[3840, 4320]]);
  } finally {
    player.dispose();
  }
});

test.each(["integral", "fractional"] as const)("checks numeric Dead caps in the full %s reply", async (mode) => {
  silentOutput(48_000);
  for (const { end, unselected } of [
    { end: 4000, unselected: false },
    { end: 4000, unselected: true },
    { end: 2880, unselected: false },
    { end: 2879, unselected: false },
  ]) {
    const changed = vi.fn();
    const startBar = unselected ? 2 : 1;
    const first = startBar - 1;
    const baseEnd = unselected ? 15_000 : 10_000;
    const player = new Player(
      async (call): Promise<Preview> => ({
        session: call.session,
        revision: call.revision,
        rate: call.rate,
        endFrame: baseEnd,
        bars: unselected
          ? [
              { number: 1, start: 0, end: 5000 },
              { number: 2, start: 5000, end: baseEnd },
            ]
          : [{ number: 1, start: 0, end: baseEnd }],
        holds: [
          { part: "guitar", key: 64, velocity: 80, start: 0, end, dead: true },
          ...(unselected ? [{ part: "guitar", key: 65, velocity: 80, start: 5000, end: 6000 }] : []),
        ],
        practice: {
          percent: 100,
          startBar,
          throughBar: startBar,
          first,
          last: first,
          peak: 1,
          ...(mode === "fractional"
            ? {
                mode,
                phase: {
                  whole: 10_000,
                  increment: 1,
                  denominator: 5,
                  bars: [2, 3],
                  holds: unselected
                    ? [
                        [0, 0],
                        [2, 2],
                      ]
                    : [[2, 2]],
                },
              }
            : { mode }),
        },
      }),
      changed,
    );
    try {
      await player.play("s", "1", startBar, true);
      const output = SilentContext.current;
      if (end > 2880) {
        expect(changed.mock.lastCall?.[0].phase).toBe("error");
        expect(output.gains).toBe(0);
        expect(output.destinationConnections).toEqual([]);
      } else {
        expect(changed.mock.lastCall?.[0].phase).toBe("playing");
        expect(output.strokes).toEqual([1440]);
        expect(output.strokeEnds).toEqual([1440 + end]);
        expect(output.destinationConnections).toHaveLength(1);
      }
    } finally {
      player.dispose();
    }
  }
});

test.each(["stop", "replace"] as const)("can %s during the detached second-voice setup", async (action) => {
  silentOutput(48_000);
  const changed = vi.fn();
  const player = new Player(async (call) => twoAttacks(call), changed);
  let replacement: Promise<void> | undefined;
  let previous: SilentContext | undefined;
  SilentContext.onOscillator = (source, output) => {
    if (source !== 2) return;
    previous = output;
    SilentContext.onOscillator = undefined;
    if (action === "replace") replacement = player.play("s", "1", 1, false);
    else player.stop();
  };
  try {
    await player.play("s", "1", 1, false);
    await replacement;
    expect(previous?.starts.map(({ frame }) => frame)).toEqual([1440]);
    expect(previous?.retiredSources).toEqual([1]);
    expect(previous?.destinationConnections).toEqual([]);
    expect(previous?.close).toHaveBeenCalledOnce();
    expect(previous?.mixer.disconnect).toHaveBeenCalledOnce();
    if (action === "replace") {
      expect(changed.mock.calls.map(([state]) => state.phase)).toEqual(["starting", "starting", "playing"]);
      expect(SilentContext.current).not.toBe(previous);
      expect(SilentContext.current.destinationConnections).toEqual([[1440, 3840]]);
    } else {
      expect(changed.mock.calls.map(([state]) => state.phase)).toEqual(["starting", "idle"]);
    }
  } finally {
    player.dispose();
  }
});

test.each(["in budget", "final clock read", "connect deadline", "connect missed attack"] as const)(
  "admits the initial output only after the %s boundary",
  async (boundary) => {
    silentOutput(48_000);
    let now = 0;
    vi.spyOn(performance, "now").mockImplementation(() => now);
    const changed = vi.fn((state: PlaybackState) => {
      if (state.phase !== "error") return;
      const retired = SilentContext.current;
      expect(retired.state).toBe("closed");
      expect(retired.destinationAttached).toBe(false);
      expect(retired.retiredSources).toEqual([1, 2]);
      expect(vi.getTimerCount()).toBe(0);
    });
    const player = new Player(async (call) => {
      now = 4990;
      return twoAttacks(call);
    }, changed);
    player.setLevel(0.75);
    SilentContext.onClockRead = (read, output) => {
      if (read !== 5) return;
      output.currentTime = 0.01;
      if (boundary === "final clock read") now = 5000;
    };
    SilentContext.onDestination = (output) => {
      if (boundary === "connect deadline") now = 5000;
      if (boundary === "connect missed attack") output.currentTime = 0.04;
    };

    try {
      await player.play("s", "1", 1, false);
      const output = SilentContext.current;
      if (boundary === "in budget") {
        expect(changed.mock.calls.map(([state]) => state.phase)).toEqual(["starting", "playing"]);
        expect(output.destinationGains).toEqual([0]);
        expect(output.effectiveMasterGain).toBeCloseTo((0.12 / Math.sqrt(2)) * 0.75);
        expect(output.destinationAttached).toBe(true);
        expect(output.destinationConnections).toEqual([[1440, 3840]]);
        expect(output.starts).toHaveLength(2);
        expect(output.gains).toBe(5);
        expect(output.clockReads).toBeLessThanOrEqual(6);
      } else {
        const late = boundary !== "final clock read";
        expect(changed.mock.calls.map(([state]) => state.phase)).toEqual(["starting", "error"]);
        expect(changed.mock.lastCall?.[0].message).toBe(
          boundary === "connect missed attack"
            ? "MIDI preview could not schedule audio in time."
            : "Audio preview did not start in time.",
        );
        expect(output.destinationGains).toEqual(late ? [0] : []);
        expect(output.destinationConnections).toEqual(late ? [[1440, 3840]] : []);
        expect(output.close).toHaveBeenCalledOnce();
        expect(output.destinationAttached).toBe(false);

        now = 0;
        SilentContext.onDestination = undefined;
        SilentContext.onClockRead = undefined;
        await player.play("s", "1", 1, false);
        expect(changed.mock.lastCall?.[0].phase).toBe("playing");
        expect(SilentContext.current.destinationGains).toEqual([0]);
        expect(SilentContext.current.effectiveMasterGain).toBeCloseTo((0.12 / Math.sqrt(2)) * 0.75);
      }
    } finally {
      player.dispose();
    }
  },
);

test.each(["stop", "replace", "interrupt", "throw"] as const)(
  "keeps the initial attachment silent through a connect-time %s",
  async (action) => {
    silentOutput(48_000);
    const changed = vi.fn();
    const player = new Player(async (call) => twoAttacks(call), changed);
    let replacement: Promise<void> | undefined;
    let previous: SilentContext | undefined;
    SilentContext.onDestination = (output) => {
      previous = output;
      SilentContext.onDestination = undefined;
      switch (action) {
        case "stop":
          player.stop();
          break;
        case "replace":
          replacement = player.play("s", "1", 1, false);
          break;
        case "interrupt":
          output.state = "interrupted";
          output.onstatechange?.();
          break;
        case "throw":
          throw new Error("Destination connection failed.");
      }
    };
    try {
      await player.play("s", "1", 1, false);
      await replacement;
      expect(previous?.destinationGains).toEqual([0]);
      expect(previous?.destinationAttached).toBe(false);
      expect(previous?.retiredSources).toEqual([1, 2]);
      expect(previous?.close).toHaveBeenCalledOnce();
      expect(previous?.mixer.disconnect).toHaveBeenCalledOnce();
      if (action === "replace") {
        expect(changed.mock.calls.map(([state]) => state.phase)).toEqual(["starting", "starting", "playing"]);
        expect(SilentContext.current).not.toBe(previous);
        expect(SilentContext.current.destinationGains).toEqual([0]);
        expect(SilentContext.current.effectiveMasterGain).toBeGreaterThan(0);
        expect(SilentContext.current.destinationAttached).toBe(true);
        expect(vi.getTimerCount()).toBe(1);
      } else {
        expect(changed.mock.calls.map(([state]) => state.phase)).toEqual([
          "starting",
          action === "stop" ? "idle" : "error",
        ]);
        if (action === "throw") expect(changed.mock.lastCall?.[0].message).toBe("Destination connection failed.");
        if (action === "interrupt") expect(changed.mock.lastCall?.[0].message).toBe("Audio output was interrupted.");
        expect(vi.getTimerCount()).toBe(0);
      }
    } finally {
      player.dispose();
    }
  },
);

test("resumes the intended level ramp after connecting at zero effective gain", async () => {
  silentOutput(48_000);
  const changed = vi.fn();
  const player = new Player(async (call) => twoAttacks(call), changed);
  player.setLevel(0.75);
  SilentContext.onOscillator = (source, output) => {
    if (source !== 2) return;
    output.currentTime = 0.004;
    player.setLevel(0.5);
  };
  let gainAfterChange: number | undefined;
  SilentContext.onDestination = (output) => {
    output.currentTime = 0.01;
    player.setLevel(0.25);
    gainAfterChange = output.effectiveMasterGain;
  };
  try {
    await player.play("s", "1", 1, false);
    const output = SilentContext.current;
    const normalization = 0.12 / Math.sqrt(2);
    expect(changed.mock.lastCall?.[0].phase).toBe("playing");
    expect(output.destinationGains).toEqual([0]);
    expect(gainAfterChange).toBe(0);
    expect(output.effectiveMasterGain).toBeCloseTo(normalization * 0.65);
    expect(output.masterRamps).toHaveLength(2);
    expect(output.masterRamps[0]?.[0]).toBeCloseTo(normalization * 0.5);
    expect(output.masterRamps[0]?.[1]).toBeCloseTo(0.019);
    expect(output.masterRamps[1]?.[0]).toBeCloseTo(normalization * 0.25);
    expect(output.masterRamps[1]?.[1]).toBeCloseTo(0.025);
  } finally {
    player.dispose();
  }
});
