import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { type PlaybackState, Player, type Preview, type PreviewCall } from "../src/playback/player.ts";
import type { PreviewClick } from "../src/playback/practice.ts";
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
  buffer: { readonly length: number } | null = null;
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

test.each([null, "off", "Both", 1, { countIn: true }])("refuses a JavaScript click mode of %j", async (click) => {
  const prepare = vi.fn(async (call: PreviewCall) => duo(call));
  const changed = vi.fn<(state: PlaybackState) => void>();
  const player = new Player(prepare, changed);
  await player.play("duo", "7", 1, false, 100, click as PreviewClick);
  expect(changed.mock.lastCall?.[0]?.phase).toBe("error");
  expect(prepare).not.toHaveBeenCalled();
  expect(SilentContext.opened).toHaveLength(0);
});

test.each(["click", "beats"] as const)("rejects an unsolicited practice %s field even when null", async (field) => {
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
      if (result !== "failure") response.resolve(duo(request));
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

test.each(["click", "beats"] as const)("rejects an envelope-level %s alongside a valid preview", async (field) => {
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
