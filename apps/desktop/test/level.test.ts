import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Editor } from "../src/editor/editor.ts";
import type { Preview, PreviewCall } from "../src/playback/player.ts";
import type { Page, ScoreChoice } from "../src/session/protocol.ts";
import { integralPreview } from "./preview-fixture.ts";

const step = { base: "quarter", dots: 0, tuplet: null } as const;

function page(session: ScoreChoice): Page {
  return {
    score: {
      session,
      revision: "4",
      measureCount: 1,
      measures: [{ measure: "bar", number: 1, meter: { beats: 4, unit: 4 } }],
      parts: [
        {
          part: "part",
          instrument: { kind: "fretted", strings: [], highestFret: 22, capo: 0 },
          staves: [
            {
              staff: "staff",
              bars: [
                {
                  measure: "bar",
                  clef: "trebleOctaveDown",
                  writtenKey: 0,
                  ladder: [],
                  voices: [{ voice: 1, cells: [{ kind: "space", onset: "0", value: step }] }],
                },
              ],
            },
          ],
        },
      ],
    },
    lastOperation: "original",
    project: { id: "1", dirty: false },
    staff: "staff",
    voice: 1,
    stops: [{ measure: "bar", number: 1, onset: "0", beat: "1", cell: 0, within: 0, event: null }],
    caret: 0,
    canUndo: true,
    canRedo: true,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((settle) => {
    resolve = settle;
  });
  return { promise, resolve };
}

function preview(call: PreviewCall): Preview {
  const bars = [{ number: 1, start: 0, end: 4800 }];
  return {
    ...integralPreview(call, bars, 2),
    endFrame: 4800,
    bars,
    holds: [
      { part: "part", key: 64, velocity: 80, start: 0, end: 2400 },
      { part: "part", key: 67, velocity: 80, start: 0, end: 2400 },
    ],
  };
}

class Gain {
  readonly gain = {
    value: 1,
    setValueAtTime: vi.fn(),
    cancelScheduledValues: vi.fn(),
    linearRampToValueAtTime: vi.fn(),
    exponentialRampToValueAtTime: vi.fn(),
  };
  readonly connect = vi.fn();
  readonly disconnect = vi.fn();
}

class Oscillator {
  readonly frequency = { value: 0 };
  readonly connect = vi.fn();
  readonly disconnect = vi.fn();
  readonly start = vi.fn();
  readonly stop = vi.fn();
}

class Output {
  static opened: Output[] = [];
  static resumeAfter: Promise<void> | undefined;
  readonly gains: Gain[] = [];
  readonly voices: Oscillator[] = [];
  readonly gainsAtVoiceCreation: number[] = [];
  readonly sampleRate = 48_000;
  readonly destination = {};
  state = "suspended";
  currentTime = 0;
  onstatechange: (() => void) | null = null;

  constructor() {
    Output.opened.push(this);
  }

  readonly resume = vi.fn(async () => {
    await Output.resumeAfter;
    if (this.state !== "closed") this.state = "running";
  });

  readonly close = vi.fn(async () => {
    this.state = "closed";
  });

  createChannelMerger() {
    return { connect: vi.fn(), disconnect: vi.fn() };
  }

  createGain(): Gain {
    const gain = new Gain();
    this.gains.push(gain);
    return gain;
  }

  createOscillator(): Oscillator {
    this.gainsAtVoiceCreation.push(this.bus.gain.value);
    const voice = new Oscillator();
    this.voices.push(voice);
    return voice;
  }

  get bus(): Gain {
    const bus = this.gains[0];
    if (!bus) throw new Error("No preview bus is connected.");
    return bus;
  }

  static latest(): Output {
    const output = Output.opened.at(-1);
    if (!output) throw new Error("Preview did not request an audio output.");
    return output;
  }
}

function windowEditor(prepare = vi.fn(async (call: PreviewCall) => preview(call))) {
  const unexpected = () => {
    throw new Error("Unexpected score operation.");
  };
  const submit = vi.fn(unexpected);
  const read = vi.fn(unexpected);
  const project = vi.fn(unexpected);
  const editor = new Editor({ open: async (example) => page(example), submit, read, project, preview: prepare });
  return { editor, submit, read, project, prepare };
}

beforeEach(() => {
  Output.opened = [];
  Output.resumeAfter = undefined;
  vi.useFakeTimers();
  vi.stubGlobal("AudioContext", Output);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("clamps finite input and changes only the window level snapshot", async () => {
  const { editor, submit, read, project, prepare } = windowEditor();
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 2 });
  const score = editor.state();
  expect(score?.typed).toBe("2");
  const levelListener = vi.fn();
  const scoreListener = vi.fn();
  const playbackListener = vi.fn();
  const projectState = editor.project();
  const unsubscribe = editor.subscribeLevel(levelListener);
  const unsubscribeScore = editor.subscribe(scoreListener);
  const unsubscribePlayback = editor.subscribePlayback(playbackListener);
  const initial = editor.previewLevel();
  expect(initial).toEqual({ volume: 100, muted: false });

  for (const invalid of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY, 130, 99.9]) {
    editor.setPreviewVolume(invalid);
    expect(editor.previewLevel()).toBe(initial);
  }
  expect(levelListener).not.toHaveBeenCalled();
  editor.setPreviewVolume(24.6);
  expect(editor.previewLevel()).toEqual({ volume: 25, muted: false });
  editor.togglePreviewMute();
  editor.setPreviewVolume(-2);
  expect(editor.previewLevel()).toEqual({ volume: 0, muted: true });
  editor.setPreviewVolume(56);
  editor.togglePreviewMute();
  expect(editor.previewLevel()).toEqual({ volume: 56, muted: false });
  expect(levelListener).toHaveBeenCalledTimes(5);
  unsubscribe();
  unsubscribe();
  editor.setPreviewVolume(102);
  expect(editor.previewLevel()).toEqual({ volume: 100, muted: false });
  expect(levelListener).toHaveBeenCalledTimes(5);

  expect(editor.state()).toBe(score);
  expect(editor.project()).toBe(projectState);
  expect(scoreListener).not.toHaveBeenCalled();
  expect(playbackListener).not.toHaveBeenCalled();
  expect(submit).not.toHaveBeenCalled();
  expect(read).not.toHaveBeenCalled();
  expect(project).not.toHaveBeenCalled();
  expect(prepare).not.toHaveBeenCalled();
  expect(Output.opened).toHaveLength(0);
  expect(vi.getTimerCount()).toBe(0);
  unsubscribeScore();
  unsubscribePlayback();
});

test("applies the newest volume before the first voice after delayed resume and preparation", async () => {
  const plan = deferred<Preview>();
  const resume = deferred<void>();
  Output.resumeAfter = resume.promise;
  const prepare = vi.fn((_call: PreviewCall) => plan.promise);
  const { editor } = windowEditor(prepare);
  await editor.open("guitar");
  editor.setPreviewVolume(43);
  const start = editor.play();
  const output = Output.latest();
  expect(output.resume).toHaveBeenCalledOnce();
  expect(prepare).not.toHaveBeenCalled();
  expect(output.gains).toHaveLength(0);
  editor.setPreviewVolume(30);
  resume.resolve();
  await vi.advanceTimersByTimeAsync(0);
  const call = { session: "guitar", revision: "4", rate: 48_000 };
  expect(prepare).toHaveBeenCalledExactlyOnceWith(call);
  editor.setPreviewVolume(37);
  expect(output.gains).toHaveLength(0);
  plan.resolve(preview(call));
  await start;

  const expectedGain = (0.12 / Math.sqrt(2)) * 0.37;
  expect(output.gainsAtVoiceCreation).toEqual([expectedGain, expectedGain]);
  expect(output.bus.gain.cancelScheduledValues).not.toHaveBeenCalled();
  expect(output.voices.map((voice) => voice.start.mock.calls)).toEqual([[[0.03]], [[0.03]]]);
  expect(output.voices.map((voice) => voice.stop.mock.calls)).toEqual([[[0.08]], [[0.08]]]);
  editor.stopPlayback();
  expect(vi.getTimerCount()).toBe(0);
});

test("starts muted, restores the stored level, and ramps without changing a loop's attacks or releases", async () => {
  const { editor, prepare } = windowEditor();
  await editor.open("guitar");
  editor.toggleLoop();
  editor.setPreviewVolume(80);
  editor.togglePreviewMute();
  await editor.play();
  const output = Output.latest();
  expect(output.gainsAtVoiceCreation).toEqual([0, 0]);

  const { gain } = output.bus;
  editor.setPreviewVolume(40);
  expect(gain.cancelScheduledValues).not.toHaveBeenCalled();
  const oldPlayback = editor.playback();
  editor.togglePreviewMute();
  const base = 0.12 / Math.sqrt(2);
  expect(gain.setValueAtTime).toHaveBeenLastCalledWith(0, 0);
  expect(gain.linearRampToValueAtTime).toHaveBeenLastCalledWith(base * 0.4, 0.015);
  expect(editor.playback()).toBe(oldPlayback);

  // Replace a ramp in flight. Its starting gain is halfway to the last target.
  output.currentTime = 0.0075;
  editor.setPreviewVolume(140);
  expect(gain.setValueAtTime).toHaveBeenLastCalledWith(base * 0.2, 0.0075);
  expect(gain.linearRampToValueAtTime).toHaveBeenLastCalledWith(base, 0.0225);
  output.currentTime = 0.04;
  await vi.advanceTimersByTimeAsync(20);
  editor.setPreviewVolume(0);
  expect(gain.setValueAtTime).toHaveBeenLastCalledWith(base, 0.04);
  expect(gain.linearRampToValueAtTime).toHaveBeenLastCalledWith(0, 0.055);
  expect(gain.cancelScheduledValues.mock.calls).toEqual([[0], [0], [0]]);

  expect(output.voices.map((voice) => voice.start.mock.calls)).toEqual(
    [0.03, 0.03, 0.13, 0.13, 0.23, 0.23].map((at) => [[at]]),
  );
  expect(output.voices.map((voice) => voice.stop.mock.calls)).toEqual(
    [0.08, 0.08, 0.18, 0.18, 0.28, 0.28].map((at) => [[at]]),
  );
  expect(output.gains).toHaveLength(9);
  const [, left, right, ...envelopes] = output.gains;
  expect(envelopes.map(({ connect }) => connect.mock.calls)).toEqual(
    Array.from({ length: 6 }, () => [[left], [right]]),
  );
  expect(Output.opened).toEqual([output]);
  expect(prepare).toHaveBeenCalledOnce();
  editor.stopPlayback();
  editor.setPreviewVolume(50);
  expect(gain.cancelScheduledValues).toHaveBeenCalledTimes(3);
  expect(output.voices.every(({ disconnect }) => disconnect.mock.calls.length === 1)).toBe(true);
  expect(envelopes.every(({ disconnect }) => disconnect.mock.calls.length === 1)).toBe(true);
  expect(output.bus.disconnect).toHaveBeenCalledOnce();
  expect(output.close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);
});

test("score replacement cancels an outstanding plan and keeps the level for the next preview", async () => {
  const pending = deferred<Preview>();
  const prepare = vi.fn((call: PreviewCall) =>
    call.session === "guitar" ? pending.promise : Promise.resolve(preview(call)),
  );
  const { editor } = windowEditor(prepare);
  await editor.open("guitar");
  const retiredPlay = editor.play();
  const old = Output.latest();
  await vi.advanceTimersByTimeAsync(0);
  editor.setPreviewVolume(25);
  await editor.open("longGuitar");
  await retiredPlay;
  pending.resolve(preview({ session: "guitar", revision: "4", rate: 48_000 }));
  expect(old.close).toHaveBeenCalledOnce();
  expect(old.gains).toHaveLength(0);
  expect(vi.getTimerCount()).toBe(0);
  await editor.play();
  const current = Output.latest();
  const expected = (0.12 / Math.sqrt(2)) * 0.25;
  expect(current.gainsAtVoiceCreation).toEqual([expected, expected]);
  expect(old.gains).toHaveLength(0);

  current.state = "suspended";
  current.onstatechange?.();
  expect(editor.playback().phase).toBe("error");
  editor.togglePreviewMute();
  expect(current.bus.gain.cancelScheduledValues).not.toHaveBeenCalled();
  expect(current.close).toHaveBeenCalledOnce();
  expect(vi.getTimerCount()).toBe(0);
});
