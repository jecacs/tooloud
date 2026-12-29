import { afterEach, expect, test, vi } from "vitest";
import { Editor } from "../src/editor/editor.ts";
import type { PlaybackState, Player, PreviewCall } from "../src/playback/player.ts";
import type { PreviewClick } from "../src/playback/practice.ts";
import type { Page, SessionPort } from "../src/session/protocol.ts";
import { DocumentDesk } from "../src/workspace/DocumentDesk.ts";

function score(): Page {
  const meter = { beats: 2, unit: 4 };
  const measure = "bar";
  return {
    score: {
      session: "test",
      revision: "0",
      measureCount: 1,
      measures: [{ measure, number: 1, meter }],
      parts: [
        {
          part: "guitar",
          instrument: {
            kind: "fretted",
            strings: [{ string: 1, open: { step: "E", alteration: 0, octave: 4 }, midi: 64 }],
            highestFret: 22,
            capo: 0,
          },
          staves: [
            {
              staff: "staff",
              bars: [
                {
                  measure,
                  clef: "trebleOctaveDown",
                  writtenKey: 0,
                  ladder: [],
                  voices: [
                    {
                      voice: 1,
                      cells: [{ kind: "space", onset: "0", value: { base: "quarter", dots: 0, tuplet: null } }],
                    },
                  ],
                },
              ],
            },
          ],
        },
      ],
    },
    lastOperation: null,
    staff: "staff",
    voice: 1,
    stops: [{ measure, number: 1, onset: "0", beat: "1", cell: 0, within: 0, event: null }],
    caret: 0,
    canUndo: false,
    canRedo: false,
  };
}

function portFor(page = score()) {
  const port = {
    open: vi.fn(async () => page),
    read: vi.fn(async () => page),
    submit: vi.fn<SessionPort["submit"]>(),
    project: vi.fn<NonNullable<SessionPort["project"]>>(),
    preview: vi.fn<NonNullable<SessionPort["preview"]>>(),
  };
  return port;
}

const starting: PlaybackState = { phase: "starting", bar: null, progress: 0, message: null };
const count: PlaybackState = {
  phase: "playing",
  countBeat: 2,
  countTotal: 2,
  countMeter: { beats: 2, unit: 4 },
  bar: null,
  progress: 0,
  message: null,
};

function supervisor() {
  const port = portFor();
  const runs: {
    readonly play: ReturnType<typeof vi.fn<Player["play"]>>;
    readonly dispose: ReturnType<typeof vi.fn<() => void>>;
    readonly settle: (state: PlaybackState) => void;
  }[] = [];
  const editor = new Editor(port, (_prepare, changed) => {
    let settle = (_state: PlaybackState) => {};
    const play = vi.fn<Player["play"]>(async () => {
      changed(starting);
      changed(await new Promise<PlaybackState>((resolve) => (settle = resolve)));
    });
    const dispose = vi.fn();
    runs.push({ play, dispose, settle: (state) => settle(state) });
    return { play, dispose };
  });
  return { editor, port, runs };
}

test("a stopped change belongs to the current Editor, preserves the score, and locks while playing", async () => {
  const { editor, port, runs } = supervisor();
  await editor.open("guitar");
  const score = editor.state();
  const before = editor.playback();
  editor.togglePracticeClick("countIn");
  expect(before).toMatchObject({ countIn: false, metronome: false });
  expect(editor.playback()).toMatchObject({ countIn: true, metronome: false });
  editor.togglePracticeClick("metronome");
  expect(editor.state()).toBe(score);

  const first = editor.play();
  expect(runs[0]?.play).toHaveBeenCalledExactlyOnceWith("test", "0", 1, false, 100, "both");
  editor.togglePracticeClick("countIn");
  expect(editor.playback()).toMatchObject({ phase: "starting", countIn: true, metronome: true });
  editor.stopPlayback();
  expect(runs[0]?.dispose).toHaveBeenCalledOnce();
  const second = editor.play();
  runs[0]?.settle(count);
  await first;
  expect(editor.playback()).toMatchObject(starting);
  expect(editor.playback()).not.toHaveProperty("countBeat");
  runs[1]?.settle(count);
  await second;
  editor.togglePracticeClick("metronome");
  expect(editor.playback()).toMatchObject({ ...count, countIn: true, metronome: true });
  expect(editor.state()).toBe(score);

  editor.stopPlayback();
  expect(editor.playback()).not.toHaveProperty("countBeat");
  expect(editor.playback()).not.toHaveProperty("countTotal");
  expect(editor.playback()).not.toHaveProperty("countMeter");
  expect(editor.playback()).toMatchObject({ phase: "idle", countIn: true, metronome: true });
  expect(port.read).not.toHaveBeenCalled();
  expect(port.submit).not.toHaveBeenCalled();
  expect(port.project).not.toHaveBeenCalled();
});

test("replacing a score at the same session and revision retires the old count", async () => {
  const { editor, port, runs } = supervisor();
  await editor.open("guitar");
  editor.togglePracticeClick("countIn");
  const pending = editor.play();
  const first = editor.state();
  await editor.open("guitar");
  expect(editor.state()).not.toBe(first);
  expect(editor.state()?.page.score.session).toBe(first?.page.score.session);
  expect(editor.state()?.page.score.revision).toBe(first?.page.score.revision);
  runs[0]?.settle(count);
  await pending;
  expect(runs[0]?.dispose).toHaveBeenCalledOnce();
  expect(editor.playback()).toMatchObject({ phase: "idle", countIn: false, metronome: false });
  expect(editor.playback()).not.toHaveProperty("countBeat");
  expect(editor.playback()).not.toHaveProperty("countTotal");
  expect(editor.playback()).not.toHaveProperty("countMeter");
  expect(port.submit).not.toHaveBeenCalled();
  expect(port.project).not.toHaveBeenCalled();
});

class SilentContext {
  static latest: SilentContext;
  readonly sampleRate = 48_000;
  state = "suspended";
  onstatechange: (() => void) | null = null;

  constructor() {
    SilentContext.latest = this;
  }

  async resume() {
    this.state = "running";
  }

  async close() {
    this.state = "closed";
  }
}

afterEach(() => vi.unstubAllGlobals());

test("switching document owners retires an unanswered prepare and keeps the count choice", async () => {
  vi.stubGlobal("AudioContext", SilentContext);
  const page = { ...score(), tabbed: true as const, scratchDirty: false };
  const port = portFor(page);
  port.open.mockResolvedValueOnce(page).mockResolvedValueOnce({
    ...page,
    score: { ...page.score, session: "test-2" },
  });
  let reject = (_error: Error) => {};
  port.preview.mockImplementation(
    async () =>
      new Promise((_resolve, fail) => {
        reject = fail;
      }),
  );
  const desk = new DocumentDesk(port);
  await desk.open();
  const first = desk.state().active;
  await desk.open();
  const second = desk.state().active;
  if (!first || !second) throw new Error("Missing the test documents.");

  expect(desk.select(first.id)).toBe(true);
  first.editor.togglePracticeClick("countIn");
  const pending = first.editor.play();
  await vi.waitFor(() => expect(port.preview).toHaveBeenCalledOnce());
  expect(first.editor.playback()).toMatchObject({ phase: "starting", countIn: true });
  const oldOutput = SilentContext.latest;

  expect(desk.select(second.id)).toBe(true);
  reject(new Error("Late preparation failure."));
  await pending;
  expect(oldOutput.state).toBe("closed");
  expect(desk.state().active).toBe(second);
  expect(second.editor.playback()).toMatchObject({ phase: "idle", countIn: false, message: null });
  expect(desk.select(first.id)).toBe(true);
  expect(first.editor.playback()).toMatchObject({ phase: "idle", countIn: true, message: null });
  expect(first.editor.playback()).not.toHaveProperty("countBeat");
  expect(port.submit).not.toHaveBeenCalled();
  expect(port.project).not.toHaveBeenCalled();
});

test.each([
  { click: undefined, percent: 100, loop: false },
  { click: undefined, percent: 50, loop: true },
  { click: "countIn", percent: 100, loop: false },
  { click: "metronome", percent: 50, loop: false },
  { click: "both", percent: 50, loop: true },
] satisfies readonly { click: PreviewClick | undefined; percent: number; loop: boolean }[])(
  "the real Player receives the stopped options and reports an error for $click at $percent%, loop $loop",
  async ({ click, percent, loop }) => {
    vi.stubGlobal("AudioContext", SilentContext);
    const port = portFor();
    port.preview.mockRejectedValue(new Error("Choose a full 4/4 bar."));
    const editor = new Editor(port);
    await editor.open("guitar");
    editor.setPreviewSpeed(percent);
    if (loop) editor.toggleLoop();
    if (click === "countIn" || click === "both") editor.togglePracticeClick("countIn");
    if (click === "metronome" || click === "both") editor.togglePracticeClick("metronome");
    const settings = { countIn: editor.playback().countIn, metronome: editor.playback().metronome };
    const request: PreviewCall = { session: "test", revision: "0", rate: 48_000 };
    const practice = {
      percent,
      startBar: 1,
      throughBar: loop ? 1 : null,
      ...(click ? { click } : {}),
    };
    await editor.play();
    expect(port.preview).toHaveBeenCalledExactlyOnceWith(
      click || percent !== 100 || loop ? { ...request, practice } : request,
    );
    expect(editor.playback()).toMatchObject({
      phase: "error",
      message: "Choose a full 4/4 bar.",
      ...settings,
    });
    expect(editor.playback()).not.toHaveProperty("countBeat");
    editor.stopPlayback();
    expect(editor.playback()).toMatchObject({ phase: "idle", ...settings });
    expect(port.submit).not.toHaveBeenCalled();
    expect(port.project).not.toHaveBeenCalled();
  },
);
