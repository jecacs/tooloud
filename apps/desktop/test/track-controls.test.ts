import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Editor, selectedNote } from "../src/editor/editor.ts";
import type { Preview, PreviewCall } from "../src/playback/player.ts";
import type { TrackMix } from "../src/playback/track-mix.ts";
import type { SessionPort } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

const defaults = { muted: false, solo: false, volume: 100, pan: 0 };
const setting = { muted: false, solo: true, volume: 61, pan: 43 };

function state(editor: Editor) {
  const current = editor.state();
  if (!current) throw new Error("No score is open.");
  return current;
}

function row(editor: Editor, index: number) {
  const { score } = state(editor).page;
  const part = score.parts[index];
  const staff = part?.staves[0]?.staff;
  const track = part && editor.trackPreview(score, part.part);
  if (!part || !track || !staff) throw new Error(`Missing track ${index + 1}.`);
  return { part: part.part, track, staff };
}

function deferredPreview() {
  let release!: (preview: Preview) => void;
  const promise = new Promise<Preview>((resolve) => {
    release = resolve;
  });
  return { promise, release };
}

const plan = ({ session, revision, rate }: PreviewCall): Preview => ({
  session,
  revision,
  rate,
  endFrame: 1,
  holds: [],
  bars: [],
});

test("per-part listening changes publish only to that row and survive score edits, Undo, Save and navigation", async () => {
  const submit = vi.fn(rust.submit);
  const read = vi.fn(rust.read);
  const project = vi.fn<NonNullable<SessionPort["project"]>>().mockResolvedValue({
    kind: "saved",
    project: { id: "1", dirty: false },
    version: "a".repeat(48),
  });
  const preview = vi.fn<NonNullable<SessionPort["preview"]>>();
  const editor = new Editor({ ...rust, submit, read, project, preview });
  await editor.open("guitarDuo");
  const { score } = state(editor).page;
  const first = row(editor, 0);
  const second = row(editor, 1);
  expect(first.part).not.toBe(second.part);
  expect(first.track.snapshot()).toEqual(defaults);
  expect(second.track.snapshot()).toEqual(defaults);
  expect(editor.trackPreview(score, second.staff)).toBeUndefined();

  await editor.perform({ do: "digit", digit: 2 });
  const pending = state(editor);
  expect(pending.typed).toBe("2");
  const firstChanged = vi.fn();
  const secondChanged = vi.fn();
  const rootChanged = vi.fn();
  const playbackChanged = vi.fn();
  const masterChanged = vi.fn();
  first.track.subscribe(firstChanged);
  const unsubscribe = second.track.subscribe(secondChanged);
  editor.subscribe(rootChanged);
  editor.subscribePlayback(playbackChanged);
  editor.subscribeLevel(masterChanged);

  second.track.update({ volume: Number.NaN, pan: -90 });
  second.track.update({ ...setting, volume: 60.8, pan: 42.7 });
  second.track.update(setting);
  expect(second.track.snapshot()).toEqual(setting);
  expect(secondChanged).toHaveBeenCalledOnce();
  unsubscribe();
  second.track.update({ volume: -5, pan: 120 });
  expect(second.track.snapshot()).toMatchObject({ volume: 0, pan: 100 });
  second.track.update(setting);
  expect(secondChanged).toHaveBeenCalledOnce();
  expect(first.track.snapshot()).toEqual(defaults);
  for (const listener of [firstChanged, rootChanged, playbackChanged, masterChanged]) {
    expect(listener).not.toHaveBeenCalled();
  }
  expect(editor.state()).toBe(pending);
  expect(pending.page.canUndo).toBe(false);
  for (const request of [submit, read, project, preview]) expect(request).not.toHaveBeenCalled();

  const original = selectedNote(pending);
  await editor.perform({ do: "confirm" });
  expect(state(editor).page.score.revision).not.toBe(score.revision);
  expect(state(editor).page.canUndo).toBe(true);
  expect(row(editor, 1).track).toBe(second.track);
  await editor.perform({ do: "undo" });
  expect(selectedNote(state(editor))).toEqual(original);
  expect(state(editor).page.canRedo).toBe(true);
  await editor.saveProject();
  expect(state(editor).page.project).toEqual({ id: "1", dirty: false });
  expect(await editor.selectTrack(second.staff, state(editor).page.score)).toBe(true);
  expect(row(editor, 1).track).toBe(second.track);
  expect(second.track.snapshot()).toEqual(setting);

  editor.setPreviewVolume(81);
  editor.togglePreviewMute();
  const old = state(editor).page.score;
  await editor.open("guitarDuo");
  expect(state(editor).page.score.session).not.toBe(old.session);
  expect(state(editor).page.score.revision).toBe(score.revision);
  expect(editor.trackPreview(old, second.part)).toBeUndefined();
  const fresh = row(editor, 1);
  second.track.update({ muted: true, pan: -100 });
  expect(fresh.track.snapshot()).toEqual(defaults);
  expect(second.track.snapshot()).toEqual(setting);
  expect(editor.previewLevel()).toEqual({ muted: true, volume: 81 });
});

test("supplies the complete part mix before preparation, on live changes and on a fresh play", async () => {
  const preview = vi.fn<NonNullable<SessionPort["preview"]>>();
  const runs: {
    readonly events: string[];
    readonly mixes: TrackMix[];
    readonly master: number[];
  }[] = [];
  const editor = new Editor({ ...rust, preview }, (prepare, notify) => {
    const events: string[] = [];
    const mixes: TrackMix[] = [];
    const master: number[] = [];
    runs.push({ events, mixes, master });
    return {
      setTrackMix: (mix) => {
        events.push("mix");
        mixes.push(mix);
      },
      setLevel: (gain) => {
        events.push("master");
        master.push(gain);
      },
      play: async (session, revision, bar) => {
        events.push("prepare");
        notify({ phase: "starting", bar: null, progress: 0, message: null });
        await prepare({ session, revision, rate: 48_000 });
        notify({ phase: "playing", bar, progress: 0, message: null });
      },
      dispose: () => events.push("dispose"),
    };
  });
  await editor.open("guitarDuo");
  const { score } = state(editor).page;
  const first = row(editor, 0);
  const second = row(editor, 1);
  second.track.update(setting);
  editor.setPreviewVolume(80);
  const pending = deferredPreview();
  preview.mockReturnValueOnce(pending.promise);
  const play = editor.play();
  const run = runs[0];
  if (!run) throw new Error("No Player was created.");
  const call = { session: score.session, revision: score.revision, rate: 48_000 };
  expect(run.events).toEqual(["mix", "master", "prepare"]);
  expect(run.mixes[0]).toEqual(
    new Map([
      [first.part, defaults],
      [second.part, setting],
    ]),
  );
  expect(run.master).toEqual([0.8]);
  expect(preview).toHaveBeenCalledExactlyOnceWith(call);
  expect(editor.playback().phase).toBe("starting");

  second.track.update({ pan: 100, volume: 52 });
  const right = { ...setting, pan: 100, volume: 52 };
  expect(run.mixes.at(-1)).toEqual(
    new Map([
      [first.part, defaults],
      [second.part, right],
    ]),
  );
  pending.release(plan(call));
  await play;
  const active = editor.playback();
  expect(active.phase).toBe("playing");
  second.track.update({ muted: true });
  expect(run.mixes.at(-1)?.get(second.part)).toEqual({ ...right, muted: true });
  editor.togglePreviewMute();
  second.track.update({ muted: false, volume: 44 });
  editor.setPreviewVolume(70);
  editor.togglePreviewMute();
  const final = new Map([
    [first.part, defaults],
    [second.part, { ...right, volume: 44 }],
  ]);
  expect(run.mixes.at(-1)).toEqual(final);
  expect(run.mixes[0]?.get(second.part)).toEqual(setting);
  expect(run.master).toEqual([0.8, 0, 0.7]);
  expect(editor.playback()).toBe(active);
  expect(preview).toHaveBeenCalledTimes(1);

  editor.stopPlayback();
  expect(run.events.at(-1)).toBe("dispose");
  expect(await editor.selectTrack(second.staff, state(editor).page.score)).toBe(true);
  preview.mockRejectedValueOnce(new Error("Preview preparation failed."));
  await editor.play();
  expect(runs[1]?.mixes).toEqual([final]);
  expect(runs[1]?.events).toEqual(["mix", "master", "prepare", "dispose"]);
  expect(editor.playback()).toMatchObject({ phase: "error", message: "Preview preparation failed." });

  const late = deferredPreview();
  preview.mockReturnValueOnce(late.promise);
  const retiredPlay = editor.play();
  expect(editor.playback().phase).toBe("starting");
  await editor.open("guitar");
  late.release(plan(call));
  await retiredPlay;
  expect(runs[2]?.events).toEqual(["mix", "master", "prepare", "dispose"]);
  expect(editor.playback().phase).toBe("idle");
  expect(row(editor, 0).track.snapshot()).toEqual(defaults);
  expect(editor.previewLevel()).toEqual({ muted: false, volume: 70 });
});
