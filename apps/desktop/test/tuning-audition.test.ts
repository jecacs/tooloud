import type { Pitch } from "@too-loud/notation-adapter";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Editor } from "../src/editor/editor.ts";
import type { TrackPreview } from "../src/editor/track-mix.ts";
import { auditionTuning } from "../src/playback/tuning-audition.ts";

class FakeNode {
  readonly connect = vi.fn();
  readonly disconnect = vi.fn();
}

class FakeGain extends FakeNode {
  readonly gain = {
    value: 1,
    setValueAtTime: vi.fn(),
    linearRampToValueAtTime: vi.fn(),
  };
}

class FakeOscillator extends FakeNode {
  type = "sine";
  readonly frequency = { value: 0 };
  onended: (() => void) | null = null;
  readonly start = vi.fn();
  readonly stop = vi.fn();
}

class FakeContext {
  static opened: FakeContext[] = [];
  static waitForResume: Promise<void> | undefined;

  readonly oscillators: FakeOscillator[] = [];
  readonly gains: FakeGain[] = [];
  readonly merger = new FakeNode();
  readonly destination = {};
  state = "suspended";
  currentTime = 0;
  onstatechange: (() => void) | null = null;

  constructor() {
    FakeContext.opened.push(this);
  }

  readonly resume = vi.fn(async () => {
    await FakeContext.waitForResume;
    if (this.state !== "closed") this.state = "running";
  });

  readonly close = vi.fn(async () => {
    this.state = "closed";
  });

  readonly createChannelMerger = vi.fn(() => this.merger);

  readonly createGain = vi.fn(() => {
    const node = new FakeGain();
    this.gains.push(node);
    return node;
  });

  readonly createOscillator = vi.fn(() => {
    const node = new FakeOscillator();
    this.oscillators.push(node);
    return node;
  });
}

function changes() {
  const listeners = new Set<() => void>();
  return {
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    emit: () => {
      for (const listener of listeners) listener();
    },
    count: () => listeners.size,
  };
}

function trackMix() {
  const events = changes();
  let settings = { muted: false, solo: false, volume: 100, pan: 0 };
  return {
    snapshot: () => settings,
    subscribe: events.subscribe,
    update: (change: Partial<typeof settings>) => {
      settings = { ...settings, ...change };
      events.emit();
    },
    count: events.count,
  } satisfies TrackPreview & { count: () => number };
}

function auditionEditor() {
  const part = (id: string) => ({
    part: id,
    instrument: { kind: "fretted", electricGuitar: true },
    staves: [{ staff: `${id}-staff` }],
  });
  const first = trackMix();
  const second = trackMix();
  const tracks = new Map([
    ["first", first],
    ["second", second],
  ]);
  let score = { session: "s1", revision: "0", parts: [part("first"), part("second")] };
  let staff = "first-staff";
  let master = { muted: false, volume: 100 };
  let phase = "idle";
  const editorEvents = changes();
  const playbackEvents = changes();
  const levelEvents = changes();
  const editor = {
    state: () => ({ page: { score, staff } }),
    trackPreview: (source: unknown, name: string) => (source === score ? tracks.get(name) : undefined),
    previewLevel: () => master,
    playback: () => ({ phase }),
    subscribe: editorEvents.subscribe,
    subscribePlayback: playbackEvents.subscribe,
    subscribeLevel: levelEvents.subscribe,
  } as unknown as Editor;
  return {
    editor,
    first,
    second,
    revise: (change: Partial<typeof score>) => {
      score = { ...score, ...change };
      editorEvents.emit();
    },
    selectSecond: () => {
      staff = "second-staff";
      editorEvents.emit();
    },
    playScore: (next: string) => {
      phase = next;
      playbackEvents.emit();
    },
    setMaster: (change: Partial<typeof master>) => {
      master = { ...master, ...change };
      levelEvents.emit();
    },
    subscriptions: () =>
      editorEvents.count() + playbackEvents.count() + levelEvents.count() + first.count() + second.count(),
  };
}

function audioOutput() {
  const output = FakeContext.opened.at(-1);
  if (!output) throw new Error("Audio was never requested.");
  return output;
}

function waitForResume() {
  let resume = () => {};
  let reject = (_error: Error) => {};
  FakeContext.waitForResume = new Promise<void>((success, failure) => {
    resume = success;
    reject = failure;
  });
  return { resume, reject };
}

const E2: Pitch = { step: "E", octave: 2, alteration: 0 };

beforeEach(() => {
  FakeContext.opened = [];
  FakeContext.waitForResume = undefined;
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", FakeContext);
});

afterEach(async () => {
  await vi.runAllTimersAsync();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("opens only on audition and previews a single open E2", async () => {
  const control = auditionEditor();
  expect(FakeContext.opened).toHaveLength(0);
  expect(control.subscriptions()).toBe(0);
  const onError = vi.fn();
  const stop = auditionTuning(control.editor, [E2], onError);
  const output = audioOutput();
  expect(output.resume).toHaveBeenCalledOnce();
  expect(output.oscillators).toHaveLength(0);
  await vi.advanceTimersByTimeAsync(0);
  expect(output.oscillators).toHaveLength(1);
  const [voice] = output.oscillators;
  const envelope = output.gains.at(-1)?.gain;
  expect(voice?.frequency.value).toBeCloseTo(82.40689);
  expect(voice?.type).toBe("triangle");
  expect(voice?.start).toHaveBeenCalledExactlyOnceWith(0.03);
  expect(envelope?.setValueAtTime).toHaveBeenNthCalledWith(1, 0, 0.03);
  expect(envelope?.linearRampToValueAtTime).toHaveBeenNthCalledWith(1, 0.08, 0.036);
  expect(envelope?.linearRampToValueAtTime).toHaveBeenNthCalledWith(2, 0, 0.23);
  expect(voice?.stop).toHaveBeenCalledExactlyOnceWith(0.23);
  voice?.onended?.();
  stop();
  expect(output.close).toHaveBeenCalledOnce();
  expect(voice?.disconnect).toHaveBeenCalledOnce();
  expect(output.merger.disconnect).toHaveBeenCalledOnce();
  expect(output.gains.every((node) => node.disconnect.mock.calls.length === 1)).toBe(true);
  expect(control.subscriptions()).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
  expect(onError).not.toHaveBeenCalled();
});

test("plays a complete sweep in supplied string order, including a pitch crossing", async () => {
  const { editor } = auditionEditor();
  const pitches: Pitch[] = [
    { step: "D", octave: 1, alteration: -1 },
    { step: "F", octave: 1, alteration: 1 },
    { step: "B", octave: 1, alteration: 0 },
    E2,
    { step: "D", octave: 3, alteration: 0 },
    { step: "A", octave: 2, alteration: 0 },
    { step: "G", octave: 3, alteration: 0 },
    { step: "B", octave: 3, alteration: 0 },
    { step: "E", octave: 4, alteration: 0 },
  ];
  const expected = [34.6478, 46.2493, 61.7354, 82.4069, 146.8324, 110, 195.9977, 246.9417, 329.6276];
  const starts = [0.03, 0.265, 0.5, 0.735, 0.97, 1.205, 1.44, 1.675, 1.91];
  auditionTuning(editor, pitches, vi.fn());
  const output = audioOutput();
  await vi.advanceTimersByTimeAsync(0);
  expect(output.oscillators).toHaveLength(9);
  output.oscillators.forEach((voice, index) => {
    expect(voice.frequency.value).toBeCloseTo(expected[index] ?? 0, 3);
    expect(voice.start.mock.calls).toHaveLength(1);
    expect(voice.start.mock.calls[0]?.[0]).toBeCloseTo(starts[index] ?? 0, 9);
  });
  await vi.advanceTimersByTimeAsync(2500);
  expect(output.close).toHaveBeenCalledOnce();
  expect(output.oscillators.every((voice) => voice.disconnect.mock.calls.length === 1)).toBe(true);
  expect(vi.getTimerCount()).toBe(0);
});

test.each([
  ["master mute", (control: ReturnType<typeof auditionEditor>) => control.setMaster({ muted: true })],
  ["part mute", (control: ReturnType<typeof auditionEditor>) => control.first.update({ muted: true })],
  ["master zero volume", (control: ReturnType<typeof auditionEditor>) => control.setMaster({ volume: 0 })],
  ["part zero volume", (control: ReturnType<typeof auditionEditor>) => control.first.update({ volume: 0 })],
  ["other part solo", (control: ReturnType<typeof auditionEditor>) => control.second.update({ solo: true })],
  ["score starting", (control: ReturnType<typeof auditionEditor>) => control.playScore("starting")],
  ["score playing", (control: ReturnType<typeof auditionEditor>) => control.playScore("playing")],
] as const)("keeps %s silent without opening output", (_label, apply) => {
  const control = auditionEditor();
  apply(control);
  const onError = vi.fn();
  auditionTuning(control.editor, [E2], onError)();
  expect(FakeContext.opened).toHaveLength(0);
  expect(vi.getTimerCount()).toBe(0);
  expect(onError).not.toHaveBeenCalled();
});

test("keeps an empty, oversized or non-MIDI pitch list silent", () => {
  const control = auditionEditor();
  const onError = vi.fn();
  for (const pitches of [[], Array<Pitch>(10).fill(E2), [{ ...E2, octave: 10 }]]) {
    auditionTuning(control.editor, pitches, onError)();
  }
  expect(FakeContext.opened).toHaveLength(0);
  expect(control.subscriptions()).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
  expect(onError).not.toHaveBeenCalled();
});

test.each([
  [-100, 0.2, 0],
  [0, 0.2, 0.2],
  [75, 0.05, 0.2],
])("uses master and part levels with linear pan %i even when both parts are soloed", async (pan, left, right) => {
  const control = auditionEditor();
  control.setMaster({ volume: 50 });
  control.first.update({ volume: 40, pan, solo: true });
  control.second.update({ solo: true });
  const stop = auditionTuning(control.editor, [E2], vi.fn());
  const output = audioOutput();
  await vi.advanceTimersByTimeAsync(0);
  const [leftChannel, rightChannel] = output.gains;
  expect(leftChannel?.gain.value).toBeCloseTo(left, 9);
  expect(rightChannel?.gain.value).toBeCloseTo(right, 9);
  expect(leftChannel?.connect).toHaveBeenCalledExactlyOnceWith(output.merger, 0, 0);
  expect(rightChannel?.connect).toHaveBeenCalledExactlyOnceWith(output.merger, 0, 1);
  stop();
});

test("retires a delayed first audition when Play replaces it", async () => {
  const control = auditionEditor();
  const waiting = waitForResume();
  const onError = vi.fn();
  const stop = auditionTuning(control.editor, [E2], onError);
  const retired = audioOutput();

  FakeContext.waitForResume = undefined;
  const stopNext = auditionTuning(control.editor, [{ step: "A", octave: 4, alteration: 0 }], onError);
  const next = audioOutput();
  expect(retired.close).toHaveBeenCalledOnce();
  stop();
  waiting.resume();
  await vi.advanceTimersByTimeAsync(0);
  expect(retired.oscillators).toHaveLength(0);
  expect(next.oscillators[0]?.frequency.value).toBe(440);
  expect(next.close).not.toHaveBeenCalled();
  expect(onError).not.toHaveBeenCalled();
  stopNext();
  expect(control.subscriptions()).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
});

test.each([true, false])("explicit stop makes late resume settlement inert (resolve=%s)", async (resolve) => {
  const control = auditionEditor();
  const waiting = waitForResume();
  const onError = vi.fn();
  const stop = auditionTuning(control.editor, [E2], onError);
  const output = audioOutput();
  stop();
  stop();
  expect(output.close).toHaveBeenCalledOnce();
  if (resolve) waiting.resume();
  else waiting.reject(new Error("Output closed before resuming."));
  await vi.advanceTimersByTimeAsync(5000);
  expect(output.oscillators).toHaveLength(0);
  expect(onError).not.toHaveBeenCalled();
  expect(control.subscriptions()).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
});

test.each([
  ["track change", (control: ReturnType<typeof auditionEditor>) => control.selectSecond()],
  ["revision change", (control: ReturnType<typeof auditionEditor>) => control.revise({ revision: "1" })],
  ["project replacement", (control: ReturnType<typeof auditionEditor>) => control.revise({ session: "s2" })],
  ["score preview starting", (control: ReturnType<typeof auditionEditor>) => control.playScore("starting")],
  ["master mute", (control: ReturnType<typeof auditionEditor>) => control.setMaster({ muted: true })],
  ["other part solo", (control: ReturnType<typeof auditionEditor>) => control.second.update({ solo: true })],
] as const)("%s cancels pending startup before any tone is scheduled", async (_label, apply) => {
  const control = auditionEditor();
  const waiting = waitForResume();
  const onError = vi.fn();
  auditionTuning(control.editor, [E2], onError);
  const output = audioOutput();
  apply(control);
  expect(output.close).toHaveBeenCalledOnce();
  waiting.resume();
  await vi.advanceTimersByTimeAsync(0);
  expect(output.oscillators).toHaveLength(0);
  expect(onError).not.toHaveBeenCalled();
  expect(control.subscriptions()).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
});

test("score preview takes over an active sweep without leaving scheduled voices connected", async () => {
  const control = auditionEditor();
  const onError = vi.fn();
  auditionTuning(control.editor, [E2, { step: "E", octave: 4, alteration: 0 }], onError);
  const output = audioOutput();
  await vi.advanceTimersByTimeAsync(0);
  expect(output.oscillators).toHaveLength(2);
  control.playScore("starting");
  expect(output.close).toHaveBeenCalledOnce();
  expect(output.oscillators.every((voice) => voice.disconnect.mock.calls.length === 1)).toBe(true);
  expect(onError).not.toHaveBeenCalled();
  expect(control.subscriptions()).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
});

test.each([true, false])("bounds resume at five seconds and ignores late settlement (resolve=%s)", async (resolve) => {
  const control = auditionEditor();
  const waiting = waitForResume();
  const onError = vi.fn();
  auditionTuning(control.editor, [E2], onError);
  const output = audioOutput();
  await vi.advanceTimersByTimeAsync(4999);
  expect(output.close).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(1);
  expect(output.close).toHaveBeenCalledOnce();
  expect(onError).toHaveBeenCalledExactlyOnceWith("Tuning preview did not start in time.");
  if (resolve) waiting.resume();
  else waiting.reject(new Error("Output rejected after timeout."));
  await vi.advanceTimersByTimeAsync(0);
  expect(output.oscillators).toHaveLength(0);
  expect(onError).toHaveBeenCalledOnce();
  expect(control.subscriptions()).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
});

test("reports missing Web Audio without scheduling work", () => {
  vi.stubGlobal("AudioContext", undefined);
  const control = auditionEditor();
  const onError = vi.fn();
  auditionTuning(control.editor, [E2], onError)();
  expect(onError).toHaveBeenCalledExactlyOnceWith("Audio output is unavailable.");
  expect(control.subscriptions()).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
});

test("reports rejected resume and releases output even when close rejects", async () => {
  const control = auditionEditor();
  const waiting = waitForResume();
  const onError = vi.fn();
  auditionTuning(control.editor, [E2], onError);
  const output = audioOutput();
  output.close.mockRejectedValueOnce(new Error("Already closed."));
  waiting.reject(new Error("Audio output is blocked."));
  await vi.advanceTimersByTimeAsync(0);
  expect(output.oscillators).toHaveLength(0);
  expect(output.close).toHaveBeenCalledOnce();
  expect(onError).toHaveBeenCalledExactlyOnceWith("Audio output is blocked.");
  expect(control.subscriptions()).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
});

test("disconnects a partially built graph and reports the failure", async () => {
  const control = auditionEditor();
  const onError = vi.fn();
  auditionTuning(control.editor, [E2], onError);
  const output = audioOutput();
  output.createOscillator.mockImplementationOnce(() => {
    throw new Error("Tone creation failed.");
  });
  await vi.advanceTimersByTimeAsync(0);
  expect(output.merger.disconnect).toHaveBeenCalledOnce();
  expect(output.gains.every((node) => node.disconnect.mock.calls.length === 1)).toBe(true);
  expect(output.close).toHaveBeenCalledOnce();
  expect(onError).toHaveBeenCalledExactlyOnceWith("Tone creation failed.");
  expect(control.subscriptions()).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
});

test("reports audio interruption and closes the graph", async () => {
  const control = auditionEditor();
  const onError = vi.fn();
  auditionTuning(control.editor, [E2], onError);
  const output = audioOutput();
  await vi.advanceTimersByTimeAsync(0);
  output.state = "suspended";
  output.onstatechange?.();
  expect(output.close).toHaveBeenCalledOnce();
  expect(output.onstatechange).toBeNull();
  expect(onError).toHaveBeenCalledExactlyOnceWith("Audio output was interrupted.");
  expect(control.subscriptions()).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
});
