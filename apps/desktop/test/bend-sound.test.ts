import type { Bend } from "@too-loud/notation-adapter";
import { afterEach, expect, test, vi } from "vitest";
import { Player, type Preview, type PreviewCall, type PreviewHold } from "../src/playback/player.ts";
import { previewScope } from "../src/playback/practice.ts";
import { transportFor } from "../src/playback/transport.ts";

const RATE = 48_000;
const LEAD = 1440;
const at = (frame: number) => (LEAD + frame) / RATE;
const rise = [
  [0, 0],
  [50, 4],
  [100, 4],
] as const;
const shape = [
  [0, 4],
  [10, 8],
  [45, 10],
  [100, 0],
] as const;
const note = (start: number, end: number, bend?: Bend): PreviewHold => ({
  part: "guitar",
  key: 67,
  velocity: 80,
  start,
  end,
  ...(bend && { bend }),
});

class Node {
  readonly connect = vi.fn();
  readonly disconnect = vi.fn();
}

class Param {
  value = 0;
  readonly cancelScheduledValues = vi.fn();
  readonly setValueAtTime = vi.fn<(value: number, time: number) => void>();
  readonly linearRampToValueAtTime = vi.fn<(value: number, time: number) => void>();
  readonly exponentialRampToValueAtTime = vi.fn();
}

class Gain extends Node {
  readonly gain = new Param();
}

class Source extends Node {
  onended: (() => void) | null = null;
  readonly start = vi.fn();
  readonly stop = vi.fn();
}

class Oscillator extends Source {
  type = "sine";
  readonly frequency = new Param();
  readonly detune = new Param();
}

class Output {
  static latest: Output | undefined;

  readonly sampleRate = RATE;
  readonly destination = {};
  readonly mixer = new Node();
  readonly gains: Gain[] = [];
  readonly oscillators: Oscillator[] = [];
  readonly controls: Source[] = [];
  currentTime = 0;
  state = "suspended";
  onstatechange: (() => void) | null = null;

  constructor() {
    Output.latest = this;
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
    const source = new Source();
    this.controls.push(source);
    return source;
  }

  createBuffer(_channels: number, length: number) {
    const samples = new Float32Array(length);
    return { length, getChannelData: () => samples };
  }

  get context() {
    return this as unknown as BaseAudioContext;
  }
}

function preview(holds: readonly PreviewHold[], barEnds: readonly number[] = [96_000]): Preview {
  return {
    session: "s",
    revision: "0",
    rate: RATE,
    endFrame: Number(barEnds.at(-1)),
    bars: barEnds.map((end, index) => ({ number: index + 1, start: barEnds[index - 1] ?? 0, end })),
    holds,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("copies all points and schedules automation only on the bent member of a unison", () => {
  const output = new Output();
  const mutable: [number, number][] = [
    [0, 0],
    [50, 4],
    [100, 4],
  ];
  const beforeGraph = vi.fn(() => {
    mutable[1]?.splice(0, 2, 20, 12);
    mutable.push([100, 12]);
  });
  const holds = [note(0, 24_000, mutable), note(0, 24_000), { ...note(0, 24_000), key: 69, vibrato: "wide" as const }];
  const transport = transportFor(output.context, preview(holds), 1, false, 1, undefined, undefined, beforeGraph);
  try {
    transport.update();
    const [bent, plain, vibrato] = output.oscillators;
    expect(output.oscillators).toHaveLength(3);
    expect(bent?.frequency.value).toBeCloseTo(391.995436, 5);
    expect(plain?.frequency.value).toBe(bent?.frequency.value);
    expect(bent?.detune.setValueAtTime).toHaveBeenCalledExactlyOnceWith(0, at(0));
    expect(bent?.detune.linearRampToValueAtTime.mock.calls).toEqual([
      [200, at(12_000)],
      [200, at(24_000)],
    ]);
    for (const carrier of [bent, plain, vibrato]) {
      expect(carrier?.start).toHaveBeenCalledExactlyOnceWith(at(0));
      expect(carrier?.stop).toHaveBeenCalledExactlyOnceWith(at(24_000));
    }
    expect(plain?.detune.linearRampToValueAtTime).not.toHaveBeenCalled();
    expect(vibrato?.detune.linearRampToValueAtTime).not.toHaveBeenCalled();
    expect(output.controls[0]?.connect).toHaveBeenCalledExactlyOnceWith(vibrato?.detune);
    expect(output.gains[3]?.gain.linearRampToValueAtTime.mock.calls).toEqual(
      output.gains[4]?.gain.linearRampToValueAtTime.mock.calls,
    );
  } finally {
    transport.dispose();
  }
});

test.each([false, true])("uses both original fractional edges with left clipping %s", (leftCut) => {
  const scope = previewScope(2, true, 70);
  if (!scope) throw new Error("Missing practice request.");
  const output = new Output();
  const originalStart = leftCut ? 400 : 1600;
  const full: Preview = {
    ...preview([note(originalStart, 5000, shape)], [1000, 4600, 8000]),
    practice: {
      ...scope,
      first: 1,
      last: 1,
      peak: 1,
      mode: "fractional",
      phase: { whole: 3600, increment: 1, denominator: 3, bars: [1, 2], holds: [[2, 0]] },
    },
  };
  const transport = transportFor(output.context, full, 2, true, 1, undefined, scope);
  try {
    for (const [index, [firstFrame, clipEnd, shiftAttack, shiftStart, age]] of [
      [0, 3600, 0, 0, leftCut ? 600 : 0],
      [3600, 7201, 1, 0, leftCut ? 599 : 0],
      [7201, 10_801, 1, 1, leftCut ? 600 : 0],
    ].entries()) {
      if (
        firstFrame === undefined ||
        clipEnd === undefined ||
        shiftAttack === undefined ||
        shiftStart === undefined ||
        age === undefined
      )
        throw new Error("Missing expected phase.");
      output.currentTime = firstFrame / RATE;
      transport.update();
      const carrier = output.oscillators[index];
      const first = leftCut ? firstFrame : firstFrame + 600 + shiftAttack - shiftStart;
      const duration = 5000 - originalStart - shiftAttack;
      const startCents = leftCut ? 400 + ((age / duration - 0.1) / 0.35) * 100 : 200;
      const endCents = (500 * (duration - (age + clipEnd - first))) / (0.55 * duration);
      expect(carrier?.start).toHaveBeenCalledExactlyOnceWith(at(first));
      expect(carrier?.stop).toHaveBeenCalledExactlyOnceWith(at(clipEnd));
      expect(carrier?.detune.setValueAtTime.mock.calls[0]?.[0]).toBeCloseTo(startCents, 9);
      expect(carrier?.detune.setValueAtTime.mock.calls[0]?.[1]).toBe(at(first));
      const ramps = carrier?.detune.linearRampToValueAtTime.mock.calls;
      expect(ramps).toHaveLength(leftCut ? 2 : 3);
      if (!leftCut) expect(ramps?.[0]).toEqual([400, at(first + duration / 10)]);
      expect(ramps?.at(-2)?.[0]).toBe(500);
      expect(ramps?.at(-2)?.[1]).toBeCloseTo(at(first + duration * 0.45 - age), 12);
      expect(ramps?.at(-1)?.[0]).toBeCloseTo(endCents, 9);
      expect(ramps?.at(-1)?.[1]).toBe(at(clipEnd));
    }
  } finally {
    transport.dispose();
  }
});

test.each([
  null,
  undefined,
  "off",
  {},
  [],
  [
    [0, 0],
    [100, 0],
  ],
  [
    [0, 2],
    [99, 2],
  ],
  [
    [0, 2],
    [51.5, 0],
    [100, 0],
  ],
  [
    [0, 2],
    [50, 2],
    [50, 3],
    [100, 4],
  ],
  [
    [0, 2],
    [100, 13],
  ],
  [
    [0, 2, 3],
    [100, 4],
  ],
  [
    [0, 4],
    [100, 2],
    [100, 0],
  ],
  [
    [0, 2],
    [10, 4],
    [20, 4],
    [30, 4],
    [100, 0],
  ],
  Object.assign(
    [
      [0, 2],
      [100, 0],
    ],
    { extra: true },
  ),
])("refuses malformed curve %j even wholly outside the selected bar", (bend) => {
  const output = new Output();
  const beforeGraph = vi.fn();
  const outside = { ...note(0, 24_000), bend } as PreviewHold;
  expect(() =>
    transportFor(
      output.context,
      preview([outside, note(52_000, 76_000)], [48_000, 96_000]),
      2,
      false,
      1,
      undefined,
      undefined,
      beforeGraph,
    ),
  ).toThrow("invalid bend");
  expect(beforeGraph).not.toHaveBeenCalled();
  expect(output.gains).toEqual([]);
});

test("refuses inherited curves and accessors without reading them", () => {
  const output = new Output();
  const plain = note(0, 24_000);
  const getter = vi.fn(() => {
    throw new Error("The getter must stay unread.");
  });
  const holds: PreviewHold[] = [
    Object.assign(Object.create({ bend: rise }), plain),
    Object.defineProperty({ ...plain }, "bend", { get: getter }),
    { ...plain, bend: Object.defineProperty([...rise], "1", { get: getter }) },
    { ...plain, bend: [Object.defineProperty([0, 1], "1", { get: getter }), [100, 0]] },
  ];
  for (const hold of holds) {
    expect(() => transportFor(output.context, preview([hold]), 1, false)).toThrow("invalid bend");
  }
  expect(getter).not.toHaveBeenCalled();
  expect(output.gains).toEqual([]);
});

test.each([
  { dead: true },
  { vibrato: "wide" },
  { tremoloBarVibrato: "slight" },
  { vibrato: "extra" },
  { key: 126 },
  { transition: { kind: "shiftSlide", to: 2 } },
])("rejects full-timeline bend conflict %j before graph setup", (conflict) => {
  const output = new Output();
  const outside = { ...note(50_000, 51_000, rise), ...conflict } as PreviewHold;
  const later = { ...note(51_000, 52_000), key: 69 };
  const holds = [note(0, 10_000), outside, later];
  const beforeGraph = vi.fn();
  expect(() =>
    transportFor(output.context, preview(holds, [48_000, 96_000]), 1, true, 1, undefined, undefined, beforeGraph),
  ).toThrow();
  expect(beforeGraph).not.toHaveBeenCalled();
  expect(output.gains).toEqual([]);
});

test("rejects an incoming connection to a bent target", () => {
  const output = new Output();
  const source = { ...note(0, 12_000), key: 64, transition: { kind: "hammerOn", to: 1 } } as const;
  expect(() => transportFor(output.context, preview([source, note(12_000, 24_000, rise)]), 1, false)).toThrow(
    "invalid fretted transition",
  );
  expect(output.gains).toEqual([]);
});

test("refuses a compatibility loop with a valid bend outside its range", () => {
  const scope = previewScope(1, true, 100);
  if (!scope) throw new Error("Missing practice request.");
  const output = new Output();
  const full: Preview = {
    ...preview([note(0, 24_000), note(52_000, 76_000, rise)], [48_000, 96_000]),
    practice: { ...scope, first: 0, last: 0, peak: 1, mode: "compatibility" },
  };
  expect(() => transportFor(output.context, full, 1, true, 1, undefined, scope)).toThrow("invalid practice timing");
  expect(output.gains).toEqual([]);
});

test("caps the bend hold sequence and retains the rolling 256-voice queue", () => {
  const output = new Output();
  const holds = Array.from({ length: 16_385 }, (_, index) => note(5 * index, 5 * (index + 1), rise));
  expect(() => transportFor(output.context, preview(holds), 1, false)).toThrow("invalid performance timeline");
  expect(output.gains).toEqual([]);
  const transport = transportFor(output.context, preview(holds.slice(0, -1)), 1, false);
  try {
    transport.update();
    expect(output.oscillators).toHaveLength(256);
    expect(output.oscillators[255]?.stop).toHaveBeenCalledExactlyOnceWith(at(1280));
    output.currentTime = at(1280);
    transport.update();
    expect(output.oscillators).toHaveLength(512);
    expect(output.oscillators[0]?.disconnect).toHaveBeenCalledOnce();
    expect(output.oscillators[256]?.start).toHaveBeenCalledExactlyOnceWith(at(1280));
  } finally {
    transport.dispose();
  }
});

test("counts each bent unison toward the 64 voices and reserves one for the click", () => {
  const output = new Output();
  const chord = Array.from({ length: 65 }, () => note(0, 48_000, rise));
  expect(() => transportFor(output.context, preview(chord), 1, false)).toThrow("invalid performance timeline");
  const scope = previewScope(1, true, 100, "metronome");
  if (!scope) throw new Error("Missing practice request.");
  const clicking = (peak: number): Preview => ({
    ...preview(chord.slice(0, peak)),
    practice: { ...scope, first: 0, last: 0, peak, mode: "integral", beats: [[0, 24_000, 48_000, 72_000]] },
  });
  expect(() => transportFor(output.context, clicking(64), 1, true, 1, undefined, scope)).toThrow(
    "metronome needs one voice",
  );
  expect(output.gains).toEqual([]);
  const transport = transportFor(output.context, clicking(63), 1, true, 1, undefined, scope);
  try {
    transport.update();
    expect(output.controls).toHaveLength(1);
    expect(output.oscillators).toHaveLength(63);
    expect(output.gains[0]?.gain.value).toBe(0.12 / Math.sqrt(63));
  } finally {
    transport.dispose();
  }
});

test.each(["automation", "clock"] as const)(
  "retires attached and partial voices after a bend %s failure",
  (failure) => {
    const output = new Output();
    const transport = transportFor(output.context, preview([note(0, 48_000), note(24_000, 48_000, rise)]), 1, false);
    try {
      transport.update();
      const opening = output.oscillators[0];
      const make = output.createOscillator.bind(output);
      vi.spyOn(output, "createOscillator").mockImplementation(() => {
        const oscillator = make();
        oscillator.detune.linearRampToValueAtTime.mockImplementation(() => {
          if (failure === "automation") throw new Error("Automation failed.");
          output.currentTime = at(24_001);
        });
        return oscillator;
      });
      output.currentTime = at(22_000);
      expect(() => transport.update()).toThrow(
        failure === "automation" ? "Automation failed." : "schedule audio in time",
      );
      const partial = output.oscillators[1];
      expect(partial?.start).not.toHaveBeenCalled();
      expect(partial?.disconnect).toHaveBeenCalledOnce();
      expect(opening?.stop.mock.calls).toEqual([[at(48_000)], []]);
      expect(opening?.disconnect).toHaveBeenCalledOnce();
      expect(output.mixer.disconnect).toHaveBeenCalledOnce();
      for (const gain of output.gains) expect(gain.disconnect).toHaveBeenCalledOnce();
    } finally {
      transport.dispose();
    }
  },
);

test("a fresh Play wins over stale bend preparation, output state and note retirement", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", Output);
  const reply = (session: string) => ({ ...preview([note(0, 24_000, rise)]), session });
  let releaseRequest: ((plan: Preview) => void) | undefined;
  let entered: (() => void) | undefined;
  const requestStarted = new Promise<void>((resolve) => {
    entered = resolve;
  });
  const changed = vi.fn();
  const player = new Player(async (call: PreviewCall) => {
    if (call.session === "pending")
      return new Promise((resolve) => {
        releaseRequest = resolve;
        entered?.();
      });
    return reply(call.session);
  }, changed);
  try {
    await player.play("first", "0", 1, false);
    const first = Output.latest;
    const staleEnded = first?.oscillators[0]?.onended;
    const staleState = first?.onstatechange;
    const pending = player.play("pending", "0", 1, false);
    await requestStarted;
    const second = Output.latest;
    await player.play("fresh", "0", 1, false);
    const fresh = Output.latest;
    releaseRequest?.(reply("pending"));
    staleEnded?.();
    staleState?.();
    await pending;
    expect(first?.oscillators[0]?.disconnect).toHaveBeenCalledOnce();
    expect(first?.close).toHaveBeenCalledOnce();
    expect(second?.gains).toEqual([]);
    expect(second?.close).toHaveBeenCalledOnce();
    expect(fresh?.oscillators[0]?.detune.linearRampToValueAtTime).toHaveBeenCalledTimes(2);
    expect(fresh?.oscillators[0]?.disconnect).not.toHaveBeenCalled();
    expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing" }));
  } finally {
    player.dispose();
  }
});
