import { expect, test, vi } from "vitest";
import { Player, type Preview, type PreviewCall, type PreviewHold } from "../src/playback/player.ts";
import { previewScope } from "../src/playback/practice.ts";
import { transportFor } from "../src/playback/transport.ts";

const RATE = 48_000;
const LEAD = 1440;
const note = (key: number, start: number, end: number, velocity = 80): PreviewHold => ({
  part: "guitar",
  key,
  start,
  end,
  velocity,
});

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

class Gain extends Node {
  readonly gain = new Param();
}

class Oscillator extends Node {
  type = "sine";
  onended: (() => void) | null = null;
  readonly start = vi.fn();
  readonly stop = vi.fn();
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

test("a legato slide ends at the target without a new carrier or envelope", () => {
  const output = new Output();
  const source = { ...note(64, 0, 24_000), transition: { kind: "legatoSlide", to: 1 } } as const;
  const transport = transportFor(output.context, preview([source, note(67, 24_000, 48_000)]), 1, false);
  try {
    transport.update();
    const [carrier] = output.oscillators;
    expect(carrier?.start).toHaveBeenCalledExactlyOnceWith(LEAD / RATE);
    expect(carrier?.stop).toHaveBeenCalledExactlyOnceWith((LEAD + 48_000) / RATE);
    expect(carrier?.detune.linearRampToValueAtTime).toHaveBeenCalledExactlyOnceWith(300, (LEAD + 24_000) / RATE);
    output.currentTime = (LEAD + 24_000 - 480) / RATE;
    transport.update();
    expect(output.oscillators).toHaveLength(1);
    expect(output.gains).toHaveLength(4);
  } finally {
    transport.dispose();
  }
});

test.each([false, true])("a compatibility loop admits a plain selection only (outside transition %s)", (outside) => {
  const scope = previewScope(1, true, 100);
  if (!scope) throw new Error("Missing practice request.");
  const output = new Output();
  const source = {
    ...note(64, 52_000, 60_000),
    ...(outside && { transition: { kind: "shiftSlide", to: 2 } as const }),
  };
  const full = {
    ...preview([note(60, 0, 24_000), source, note(67, 60_000, 80_000)], [48_000, 96_000]),
    practice: { ...scope, first: 0, last: 0, peak: 1, mode: "compatibility" } as const,
  };
  const beforeGraph = vi.fn();
  const prepare = () => transportFor(output.context, full, 1, true, 1, undefined, scope, beforeGraph);
  if (outside) {
    expect(prepare).toThrow("MIDI preview returned invalid practice timing.");
    expect(beforeGraph).not.toHaveBeenCalled();
    expect(output.gains).toEqual([]);
  } else {
    const transport = prepare();
    try {
      expect(transport.update()?.compatibility).toBe(true);
    } finally {
      transport.dispose();
    }
  }
});

const linked = (hold: PreviewHold, kind: NonNullable<PreviewHold["transition"]>["kind"], to: number): PreviewHold => ({
  ...hold,
  transition: { kind, to },
});
const at = (frame: number) => (LEAD + frame) / RATE;
const asFrame = (seconds: number) => Math.round(seconds * RATE) - LEAD;

test("nonadjacent endpoints keep their unisons and a mixed phrase splits only at Shift", () => {
  const output = new Output();
  const holds = [
    linked(note(64, 0, 24_000), "legatoSlide", 2),
    note(64, 0, 18_000),
    linked(note(67, 24_000, 26_400, 40), "hammerOn", 4),
    note(67, 24_000, 26_000),
    linked(note(71, 26_400, 28_800, 100), "shiftSlide", 5),
    linked(note(76, 28_800, 31_200), "pullOff", 6),
    note(72, 31_200, 36_000),
  ];
  const transport = transportFor(output.context, preview(holds), 1, false);
  try {
    transport.update();
    output.currentTime = at(22_000);
    transport.update();
    output.currentTime = at(27_000);
    transport.update();
    const [opening, firstUnison, secondUnison, afterShift] = output.oscillators;
    expect(output.oscillators).toHaveLength(4);
    expect(opening?.stop).toHaveBeenCalledExactlyOnceWith(at(28_800));
    expect(opening?.detune.setValueAtTime.mock.calls.map(([cents, seconds]) => [cents, asFrame(seconds)])).toEqual([
      [0, 18_240],
      [700, 26_400],
      [700, 27_600],
    ]);
    expect(opening?.detune.linearRampToValueAtTime.mock.calls).toEqual([
      [300, at(24_000)],
      [1200, at(28_800)],
    ]);
    expect(firstUnison?.stop).toHaveBeenCalledExactlyOnceWith(at(18_000));
    expect(secondUnison?.start).toHaveBeenCalledExactlyOnceWith(at(24_000));
    expect(secondUnison?.detune.setValueAtTime).not.toHaveBeenCalled();
    expect(afterShift?.frequency.value).toBeCloseTo(659.2551, 3);
    expect(afterShift?.start).toHaveBeenCalledExactlyOnceWith(at(28_800));
    expect(afterShift?.stop).toHaveBeenCalledExactlyOnceWith(at(36_000));
    expect(afterShift?.detune.setValueAtTime).toHaveBeenCalledExactlyOnceWith(-400, at(31_200));
    expect(afterShift?.detune.linearRampToValueAtTime).not.toHaveBeenCalled();

    const sustain = (velocity: number) => (velocity / 127) * 0.3;
    const envelope = output.gains[3]?.gain;
    expect(envelope?.exponentialRampToValueAtTime.mock.calls).toEqual([[sustain(80), at(3744)]]);
    expect(envelope?.setValueAtTime.mock.calls.map(([level, seconds]) => [level, asFrame(seconds)])).toEqual([
      [0, 0],
      [sustain(80), 24_000],
      [sustain(40), 26_400],
      [sustain(100), 28_200],
    ]);
    expect(envelope?.linearRampToValueAtTime.mock.calls.map(([level, seconds]) => [level, asFrame(seconds)])).toEqual([
      [80 / 127, 144],
      [sustain(40), 24_240],
      [sustain(100), 26_640],
      [0, 28_800],
    ]);
  } finally {
    transport.dispose();
  }
});

test.each([1, 2])("drops only the missing incident edge and restarts the phrase on a bar %i loop wrap", (startBar) => {
  const output = new Output();
  const scope = previewScope(startBar, { throughBar: startBar + 1 }, 100);
  if (!scope) throw new Error("Missing practice request.");
  const fixture = preview(
    [linked(note(64, 0, 2400), "hammerOn", 1), linked(note(67, 2400, 4800), "legatoSlide", 2), note(64, 4800, 7200)],
    [2400, 4800, 7200],
  );
  const full = {
    ...fixture,
    practice: { ...scope, first: startBar - 1, last: startBar, peak: 1, mode: "integral" } as const,
  };
  const transport = transportFor(output.context, full, startBar, { throughBar: startBar + 1 }, 1, undefined, scope);
  try {
    transport.update();
    expect(output.oscillators).toHaveLength(1);
    output.currentTime = at(3600);
    transport.update();
    expect(output.oscillators).toHaveLength(4);
    for (const [index, start] of [0, 4800, 9600, 14_400].entries()) {
      const carrier = output.oscillators[index];
      expect(carrier?.start).toHaveBeenCalledExactlyOnceWith(at(start));
      expect(carrier?.stop).toHaveBeenCalledExactlyOnceWith(at(start + 4800));
      if (startBar === 1) {
        expect(carrier?.frequency.value).toBeCloseTo(329.6276, 3);
        expect(carrier?.detune.setValueAtTime).toHaveBeenCalledExactlyOnceWith(300, at(start + 2400));
        expect(carrier?.detune.linearRampToValueAtTime).not.toHaveBeenCalled();
      } else {
        expect(carrier?.frequency.value).toBeCloseTo(391.9954, 3);
        expect(carrier?.detune.setValueAtTime).toHaveBeenCalledTimes(1);
        const [cents, time] = carrier?.detune.setValueAtTime.mock.calls[0] ?? [];
        expect(cents).toBe(0);
        expect(time).toBeCloseTo(at(start + 1200), 12);
        expect(carrier?.detune.linearRampToValueAtTime).toHaveBeenCalledExactlyOnceWith(-300, at(start + 2400));
      }
    }
  } finally {
    transport.dispose();
  }
  expect(output.oscillators.every(({ disconnect }) => disconnect.mock.calls.length === 1)).toBe(true);
});

test("uses both clipped segment lengths for a short slide, normal attack, capped smoothing and release", () => {
  const scope = previewScope(2, true, 100);
  if (!scope) throw new Error("Missing practice request.");
  const output = new Output();
  const full = {
    ...preview(
      [linked(note(64, 0, 24_000), "legatoSlide", 1), note(67, 24_000, 48_000, 100)],
      [23_760, 24_480, 48_000],
    ),
    practice: { ...scope, first: 1, last: 1, peak: 1, mode: "integral" } as const,
  };
  const transport = transportFor(output.context, full, 2, true, 1, undefined, scope);
  try {
    transport.update();
    const [carrier] = output.oscillators;
    const envelope = output.gains[3]?.gain;
    expect(carrier?.detune.setValueAtTime.mock.calls[0]?.[1]).toBeCloseTo(at(120), 12);
    expect(carrier?.detune.linearRampToValueAtTime).toHaveBeenCalledExactlyOnceWith(300, at(240));
    expect(carrier?.start).toHaveBeenCalledExactlyOnceWith(at(0));
    expect(carrier?.stop).toHaveBeenCalledExactlyOnceWith(at(720));
    expect(
      envelope?.exponentialRampToValueAtTime.mock.calls.map(([level, seconds]) => [level, asFrame(seconds)]),
    ).toEqual([[(80 / 127) * 0.3, 120]]);
    expect(envelope?.linearRampToValueAtTime.mock.calls.map(([level, seconds]) => [level, asFrame(seconds)])).toEqual([
      [80 / 127, 60],
      [(100 / 127) * 0.3, 360],
      [0, 720],
    ]);
    expect(envelope?.setValueAtTime.mock.calls.map(([, seconds]) => asFrame(seconds))).toEqual([0, 240, 600]);
  } finally {
    transport.dispose();
  }
});

function fractionalFixture(scope: NonNullable<ReturnType<typeof previewScope>>, lastSourceToken: number): Preview {
  return {
    ...preview(
      [
        linked(note(62, 0, 950), "hammerOn", 1),
        linked(note(64, 950, 2200), "legatoSlide", 2),
        linked(note(67, 2200, 4600), "hammerOn", 3),
        note(69, 4600, 6000),
      ],
      [1000, 4600, 8000],
    ),
    practice: {
      ...scope,
      mode: "fractional",
      first: 1,
      last: 1,
      peak: 1,
      phase: {
        whole: 3600,
        increment: 1,
        denominator: 3,
        bars: [1, 2],
        holds: [
          [0, 0],
          [2, 0],
          [0, lastSourceToken],
          [2, 1],
        ],
      },
    },
  };
}

test("projects exact repeating joins and ignores a strictly outside hold's zero placeholders", () => {
  const scope = previewScope(2, true, 70);
  if (!scope) throw new Error("Missing practice request.");
  const output = new Output();
  const transport = transportFor(output.context, fractionalFixture(scope, 2), 2, true, 1, undefined, scope);
  try {
    const expected = [
      [0, 1200, 3600],
      [3600, 4800, 7201],
      [7201, 8400, 10_801],
      [10_801, 12_001, 14_401],
      [14_401, 15_601, 18_002],
      [18_002, 19_201, 21_602],
    ] as const;
    for (const [poll, queued] of [
      [0, 1],
      [3600, 4],
      [7201, 5],
      [10_801, 6],
    ] as const) {
      output.currentTime = poll / RATE;
      transport.update();
      expect(output.oscillators).toHaveLength(queued);
    }
    for (const [index, [start, join, end]] of expected.entries()) {
      const carrier = output.oscillators[index];
      expect(carrier?.frequency.value).toBeCloseTo(329.6276, 3);
      expect(carrier?.start).toHaveBeenCalledExactlyOnceWith(at(start));
      expect(carrier?.stop).toHaveBeenCalledExactlyOnceWith(at(end));
      expect(carrier?.detune.setValueAtTime.mock.calls[0]?.[1]).toBeCloseTo(at((start + join) / 2), 12);
      expect(carrier?.detune.linearRampToValueAtTime).toHaveBeenCalledExactlyOnceWith(300, at(join));
      expect(carrier?.detune.setValueAtTime).toHaveBeenCalledTimes(1);
    }
  } finally {
    transport.dispose();
  }
  expect(output.oscillators.every(({ disconnect }) => disconnect.mock.calls.length === 1)).toBe(true);
});

test("refuses a falsified real phase token at a rounded range boundary before preparing any graph", () => {
  const scope = previewScope(2, true, 70);
  if (!scope) throw new Error("Missing practice request.");
  const output = new Output();
  const beforeGraph = vi.fn();
  expect(() =>
    transportFor(output.context, fractionalFixture(scope, 1), 2, true, 1, undefined, scope, beforeGraph),
  ).toThrow("MIDI preview returned invalid practice timing.");
  expect(beforeGraph).not.toHaveBeenCalled();
  expect(output.gains).toEqual([]);
  expect(output.oscillators).toEqual([]);
});

test.each([
  null,
  undefined,
  [],
  true,
  { kind: "shiftSlide" },
  { to: 1 },
  { kind: "off", to: 1 },
  { kind: "ShiftSlide", to: 1 },
  { kind: "shiftSlide", to: "1" },
  { kind: "shiftSlide", to: -1 },
  { kind: "shiftSlide", to: 0 },
  { kind: "shiftSlide", to: 1.5 },
  { kind: "shiftSlide", to: Number.NaN },
  { kind: "shiftSlide", to: 2 },
  { kind: "shiftSlide", to: 1, extra: true },
  { kind: "shiftSlide", to: 1, [Symbol("hidden")]: true },
  Object.assign(Object.create({ kind: "shiftSlide" }), { to: 1 }),
])("rejects malformed edge %j before preflight or graph setup", (transition) => {
  const output = new Output();
  const beforeGraph = vi.fn();
  const holds = [{ ...note(64, 0, 24_000), transition }, note(67, 24_000, 48_000)] as PreviewHold[];
  expect(() => transportFor(output.context, preview(holds), 1, false, 1, undefined, undefined, beforeGraph)).toThrow(
    "invalid fretted transition",
  );
  expect(beforeGraph).not.toHaveBeenCalled();
  expect(output.gains).toEqual([]);
});

test.each(["transitionTo", "transitionFrom", "transition_to"])("rejects wire alias %s", (alias) => {
  const output = new Output();
  const holds = [{ ...note(64, 0, 24_000), [alias]: 1 }, note(67, 24_000, 48_000)];
  expect(() => transportFor(output.context, preview(holds), 1, false)).toThrow("invalid fretted transition");
  expect(output.gains).toEqual([]);
});

test("rejects inherited transition fields and accessors without calling their getters", () => {
  const output = new Output();
  const base = note(64, 0, 24_000);
  const getter = vi.fn(() => {
    throw new Error("A getter must never be called.");
  });
  const marked = { kind: "shiftSlide", to: 1 };
  const offered: PreviewHold[] = [
    Object.assign(Object.create({ transition: marked }), base),
    Object.defineProperty({ ...base }, "transition", { get: getter }),
    { ...base, transition: Object.defineProperty({ ...marked }, "kind", { get: getter }) },
    { ...base, transition: Object.defineProperty({ ...marked }, "to", { get: getter }) },
  ];
  for (const hold of offered) {
    expect(() => transportFor(output.context, preview([hold, note(67, 24_000, 48_000)]), 1, false)).toThrow(
      "invalid fretted transition",
    );
  }
  expect(getter).not.toHaveBeenCalled();
  expect(output.gains).toEqual([]);
});

test("snapshots an own data edge before preflight and never shares the wire object's identity", () => {
  const output = new Output();
  const transition = { kind: "hammerOn", to: 1 } as const;
  const source = { ...note(64, 0, 24_000), transition };
  const beforeGraph = vi.fn(() => Object.assign(transition, { kind: "shiftSlide", to: 999 }));
  const transport = transportFor(
    output.context,
    preview([source, note(67, 24_000, 48_000)]),
    1,
    false,
    1,
    undefined,
    undefined,
    beforeGraph,
  );
  try {
    transport.update();
    expect(beforeGraph).toHaveBeenCalledOnce();
    expect(output.oscillators[0]?.detune.setValueAtTime).toHaveBeenCalledExactlyOnceWith(300, at(24_000));
    expect(output.oscillators[0]?.stop).toHaveBeenCalledExactlyOnceWith(at(48_000));
  } finally {
    transport.dispose();
  }
});

test.each([
  { name: "gap", target: note(67, 24_001, 48_000) },
  { name: "overlap", target: note(67, 23_999, 48_000) },
  { name: "duplicate key", target: note(64, 24_000, 48_000) },
  { name: "cross-part", target: { ...note(67, 24_000, 48_000), part: "other" } },
  { name: "descending hammer", kind: "hammerOn", target: note(62, 24_000, 48_000) },
  { name: "ascending pull", kind: "pullOff", target: note(67, 24_000, 48_000) },
  { name: "Dead source", source: { ...note(64, 0, 2400), dead: true }, target: note(67, 2400, 48_000) },
  { name: "Dead destination", target: { ...note(67, 24_000, 26_000), dead: true } },
  {
    name: "note vibrato source",
    source: { ...note(64, 0, 24_000), vibrato: "wide" },
    target: note(67, 24_000, 48_000),
  },
  { name: "note vibrato destination", target: { ...note(67, 24_000, 48_000), vibrato: "slight" } },
  {
    name: "bar vibrato source",
    source: { ...note(64, 0, 24_000), tremoloBarVibrato: "slight" },
    target: note(67, 24_000, 48_000),
  },
  { name: "bar vibrato destination", target: { ...note(67, 24_000, 48_000), tremoloBarVibrato: "wide" } },
] as const)("rejects an edge with $name in the full hold sequence", (example) => {
  const output = new Output();
  const source = "source" in example ? example.source : note(64, 0, 24_000);
  const kind = "kind" in example ? example.kind : "legatoSlide";
  const holds = [linked(source, kind, 1), example.target, note(72, 60_000, 84_000)];
  expect(() => transportFor(output.context, preview(holds, [48_000, 96_000]), 2, false)).toThrow(
    "invalid fretted transition",
  );
  expect(output.gains).toEqual([]);
});

test("rejects duplicate incoming links even wholly outside the selected integral loop", () => {
  const output = new Output();
  const scope = previewScope(1, true, 100);
  if (!scope) throw new Error("Missing practice request.");
  const full = {
    ...preview(
      [
        note(64, 0, 24_000),
        linked(note(64, 50_000, 60_000), "hammerOn", 3),
        linked(note(65, 50_000, 60_000), "legatoSlide", 3),
        note(67, 60_000, 80_000),
      ],
      [48_000, 96_000],
    ),
    practice: { ...scope, first: 0, last: 0, peak: 2, mode: "integral" } as const,
  };
  expect(() => transportFor(output.context, full, 1, true, 1, undefined, scope)).toThrow("invalid fretted transition");
  expect(output.gains).toEqual([]);
});

test("rejects a one-frame audible segment even within a long carrier", () => {
  const output = new Output();
  const holds = [linked(note(64, 0, 1), "legatoSlide", 1), note(67, 1, 48_000)];
  expect(() => transportFor(output.context, preview(holds), 1, false)).toThrow("only one output frame");
  expect(output.gains).toEqual([]);
});

test("prepares the maximum forward chain without recursion and rejects the next wire hold", () => {
  const count = 16_384;
  const holds = Array.from({ length: count + 1 }, (_, index) => {
    const up = index % 2 === 0;
    const hold = note(up ? 64 : 67, 2 * index, 2 * (index + 1));
    return index < count ? linked(hold, up ? "hammerOn" : "pullOff", index + 1) : hold;
  });
  const output = new Output();
  expect(() => transportFor(output.context, preview(holds), 1, false)).toThrow("invalid performance timeline");
  expect(output.gains).toEqual([]);

  const last = note(67, 2 * (count - 1), 2 * count);
  const transport = transportFor(output.context, preview([...holds.slice(0, count - 1), last]), 1, false);
  try {
    transport.update();
    expect(output.oscillators).toHaveLength(1);
    expect(output.oscillators[0]?.stop).toHaveBeenCalledExactlyOnceWith(at(2 * count));
    expect(output.oscillators[0]?.detune.setValueAtTime).toHaveBeenCalledTimes(count - 1);
  } finally {
    transport.dispose();
  }
});

test("keeps a lifetime per carrier in the rolling 256-voice queue", () => {
  const holds = Array.from({ length: 300 }, (_, index) => [
    linked(note(64, 10 * index, 10 * index + 5), "hammerOn", 2 * index + 1),
    note(67, 10 * index + 5, 10 * (index + 1)),
  ]).flat();
  const output = new Output();
  const transport = transportFor(output.context, preview(holds), 1, false);
  try {
    transport.update();
    expect(output.oscillators).toHaveLength(256);
    expect(output.oscillators[255]?.stop).toHaveBeenCalledExactlyOnceWith(at(2560));
    output.currentTime = at(2560);
    transport.update();
    expect(output.oscillators).toHaveLength(300);
    expect(output.oscillators[0]?.disconnect).toHaveBeenCalledOnce();
    expect(output.oscillators[256]?.start).toHaveBeenCalledExactlyOnceWith(at(2560));
  } finally {
    transport.dispose();
  }
});

test("normalizes for independent holds and preserves the 64-voice and metronome admission limits", () => {
  const output = new Output();
  const chord = Array.from({ length: 63 }, () => note(64, 0, 48_000));
  const holds = [linked(note(64, 0, 24_000), "hammerOn", 64), ...chord, note(67, 24_000, 48_000)];
  expect(() => transportFor(output.context, preview([...holds, note(67, 24_000, 48_000)]), 1, false)).toThrow(
    "invalid performance timeline",
  );
  expect(output.gains).toEqual([]);
  const scope = previewScope(1, true, 100, "metronome");
  if (!scope) throw new Error("Missing practice request.");
  const ordinary = preview(holds);
  const clicking: Preview = {
    ...ordinary,
    practice: { ...scope, first: 0, last: 0, peak: 64, mode: "integral", beats: [[0, 24_000, 48_000, 72_000]] },
  };
  expect(() => transportFor(output.context, clicking, 1, true, 1, undefined, scope)).toThrow(
    "metronome needs one voice",
  );
  expect(output.gains).toEqual([]);
  const transport = transportFor(output.context, ordinary, 1, false);
  try {
    transport.update();
    expect(output.gains[0]?.gain.value).toBe(0.12 / 8);
    expect(output.oscillators).toHaveLength(64);
  } finally {
    transport.dispose();
  }
});

test.each(["automation", "clock"] as const)(
  "retires attached and partial nodes after a later %s failure",
  (failure) => {
    const output = new Output();
    const holds = [note(59, 0, 48_000), linked(note(64, 24_000, 30_000), "legatoSlide", 2), note(67, 30_000, 36_000)];
    const transport = transportFor(output.context, preview(holds), 1, false);
    try {
      transport.update();
      const [opening] = output.oscillators;
      expect(output.gains[0]?.connect).toHaveBeenCalledExactlyOnceWith(output.destination);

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
      const [, partial] = output.oscillators;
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

test("disconnects a partially built mixer before an invalid initial clock can attach it", () => {
  const output = new Output();
  output.currentTime = Number.NaN;
  const holds = [linked(note(64, 0, 24_000), "legatoSlide", 1), note(67, 24_000, 48_000)];
  expect(() => transportFor(output.context, preview(holds), 1, false)).toThrow("exceeded the output clock range");
  expect(output.gains).toHaveLength(3);
  expect(output.gains[0]?.connect).not.toHaveBeenCalled();
  expect(output.oscillators).toEqual([]);
  expect(output.mixer.disconnect).toHaveBeenCalledOnce();
  for (const gain of output.gains) expect(gain.disconnect).toHaveBeenCalledOnce();
});

test("a Stop during transition automation prevents attachment", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", Output);
  const holds = [linked(note(64, 0, 24_000), "legatoSlide", 1), note(67, 24_000, 48_000)];
  const changed = vi.fn();
  const player = new Player(async (call) => ({ ...preview(holds), session: call.session }), changed);
  const make = Output.prototype.createOscillator;
  const setup = vi.spyOn(Output.prototype, "createOscillator").mockImplementation(function (this: Output) {
    const oscillator = make.call(this);
    oscillator.detune.linearRampToValueAtTime.mockImplementation(() => player.stop());
    return oscillator;
  });
  try {
    await player.play("s", "0", 1, false);
    const output = Output.latest;
    expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "idle" }));
    expect(output?.oscillators[0]?.start).not.toHaveBeenCalled();
    expect(output?.oscillators[0]?.disconnect).toHaveBeenCalledOnce();
    expect(output?.gains[0]?.connect).not.toHaveBeenCalled();
    expect(output?.close).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    setup.mockRestore();
    player.dispose();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  }
});

test("a newer Play wins over stale connected material and its retirement callback", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", Output);
  const holds = [linked(note(64, 0, 24_000), "legatoSlide", 1), note(67, 24_000, 48_000)];
  let staleRequest: ((reply: Preview) => void) | undefined;
  let requested: (() => void) | undefined;
  const requestStarted = new Promise<void>((resolve) => {
    requested = resolve;
  });
  const reply = (call: PreviewCall) => ({ ...preview(holds), session: call.session });
  const changed = vi.fn();
  const player = new Player(async (call) => {
    if (call.session === "pending") {
      return new Promise((resolve) => {
        staleRequest = resolve;
        requested?.();
      });
    }
    return reply(call);
  }, changed);
  try {
    await player.play("first", "0", 1, false);
    const first = Output.latest;
    const staleEnded = first?.oscillators[0]?.onended;
    const pending = player.play("pending", "0", 1, false);
    await requestStarted;
    const second = Output.latest;
    await player.play("last", "0", 1, false);
    const winning = Output.latest;
    if (!winning) throw new Error("Missing winning output.");
    staleRequest?.(reply({ session: "pending", revision: "0", rate: RATE }));
    staleEnded?.();
    await pending;

    expect(first?.oscillators[0]?.disconnect).toHaveBeenCalledOnce();
    expect(first?.close).toHaveBeenCalledOnce();
    expect(second?.gains).toEqual([]);
    expect(second?.close).toHaveBeenCalledOnce();
    expect(winning.gains[0]?.connect).toHaveBeenCalledExactlyOnceWith(winning.destination);
    expect(winning.oscillators[0]?.disconnect).not.toHaveBeenCalled();
    expect(changed).toHaveBeenLastCalledWith(expect.objectContaining({ phase: "playing" }));
  } finally {
    player.dispose();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  }
});
