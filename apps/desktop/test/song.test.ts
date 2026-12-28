import { expect, test, vi } from "vitest";
import { Editor } from "../src/editor/editor.ts";
import { isSaveShortcut } from "../src/editor/keys.ts";
import type { PlaybackState, Preview, PreviewCall } from "../src/playback/player.ts";
import { CallError } from "../src/session/port.ts";
import type { Page, ProjectResult, SessionPort } from "../src/session/protocol.ts";

function score(session = "test-a", revision = "0"): Page {
  const value = { base: "quarter", dots: 0, tuplet: null } as const;
  const open = { step: "E", alteration: 0, octave: 4 } as const;
  return {
    score: {
      session,
      revision,
      measureCount: 1,
      measures: [{ measure: "bar", number: 1, meter: { beats: 4, unit: 4 } }],
      parts: [
        {
          part: "part",
          instrument: { kind: "fretted", strings: [{ string: 1, open, midi: 64 }], highestFret: 22, capo: 0 },
          staves: [
            {
              staff: "staff",
              bars: [
                {
                  measure: "bar",
                  clef: "trebleOctaveDown",
                  writtenKey: 0,
                  ladder: [],
                  voices: [{ voice: 1, cells: [{ kind: "space", onset: "0", value }] }],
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
    stops: [{ measure: "bar", number: 1, onset: "0", beat: "1", cell: 0, within: 0, event: null }],
    caret: 0,
    canUndo: false,
    canRedo: false,
  };
}

function portFor(page = score()): SessionPort {
  return {
    open: async () => page,
    read: async () => page,
    submit: vi.fn(async () => {
      throw new Error("unexpected edit");
    }),
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((settle, fail) => {
    resolve = settle;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const starting: PlaybackState = { phase: "starting", bar: null, progress: 0, message: null };
const playing: PlaybackState = { phase: "playing", bar: 1, progress: 0.25, message: null };

test("Play starts in the gesture, keeps a pending fret, and Stop cancels a late preparation", async () => {
  const plan = deferred<Preview>();
  const preview = vi.fn((_call: PreviewCall) => plan.promise);
  const dispose = vi.fn();
  const port = { ...portFor(), preview };
  const editor = new Editor(port, (prepare, changed) => ({
    play: async (session, revision, bar, loop) => {
      expect({ bar, loop }).toEqual({ bar: 1, loop: true });
      changed(starting);
      await prepare({ session, revision, rate: 48000 });
      changed(playing);
    },
    dispose,
  }));

  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 2 });
  await editor.play();
  expect(editor.state()?.typed).toBe("2");
  expect(port.submit).not.toHaveBeenCalled();
  expect(editor.playback()).toMatchObject({ phase: "error", message: expect.stringContaining("finish the fret") });
  expect(preview).not.toHaveBeenCalled();

  await editor.perform({ do: "cancel" });
  editor.toggleLoop();
  const begin = editor.play();
  expect(editor.playback().phase).toBe("starting");
  expect(preview).toHaveBeenCalledExactlyOnceWith({ session: "test-a", revision: "0", rate: 48000 });
  editor.stopPlayback();
  expect(dispose).toHaveBeenCalledOnce();
  plan.resolve({ session: "test-a", revision: "0", rate: 48000, endFrame: 96000, holds: [], bars: [] });
  await begin;
  expect(editor.playback()).toMatchObject({ phase: "idle", bar: null, progress: 0 });
});

test("late playback updates from an older revision and a previous start cannot replace current transport state", async () => {
  const starts: ((state: PlaybackState) => void)[] = [];
  const disposes = vi.fn();
  const original = score();
  const editor = new Editor(
    {
      ...portFor(original),
      preview: vi.fn(),
      submit: async ({ operation }) => ({
        reply: {
          result: "done",
          operation,
          revision: "1",
          change: { kind: "edited", transaction: "transaction", notes: [], events: [] },
        },
        page: { ...score("test-a", "1"), lastOperation: operation, canUndo: true },
      }),
    },
    (_prepare, changed) => ({
      play: async () => {
        starts.push(changed);
        changed(starting);
      },
      dispose: disposes,
    }),
  );

  await editor.open("guitar");
  await editor.play();
  await editor.play();
  expect(disposes).toHaveBeenCalledOnce();
  starts[0]?.(playing);
  expect(editor.playback().phase).toBe("starting");
  starts[1]?.(playing);
  expect(editor.playback().phase).toBe("playing");

  await editor.perform({ do: "digit", digit: 0 });
  expect(editor.state()?.page.score.revision).toBe("1");
  expect(disposes).toHaveBeenCalledTimes(2);
  starts[1]?.(playing);
  expect(editor.playback().phase).toBe("idle");
});

test("unknown Save results require the identical explicit retry, even after custody reconciliation", async () => {
  const initial = score();
  const adopted = { ...initial, project: { id: "1", dirty: true } };
  const clean = { id: "1", dirty: false };
  const project = vi.fn<NonNullable<SessionPort["project"]>>();
  project
    .mockRejectedValueOnce(new Error("lost after adoption"))
    .mockResolvedValueOnce({ kind: "saved", project: clean, version: "a".repeat(32) })
    .mockResolvedValueOnce({ kind: "saved", project: clean, version: "a".repeat(48) });
  const read = vi.fn(async () => adopted);
  const port = { ...portFor(initial), project, read, preview: vi.fn() };
  const editor = new Editor(port);
  await editor.open("guitar");
  const selection = editor.state()?.selected;

  await editor.saveProject();
  expect(editor.state()?.page.project).toEqual(adopted.project);
  expect(editor.state()?.page.score).toBe(initial.score);
  expect(editor.state()?.selected).toBe(selection);
  expect(read).toHaveBeenCalledOnce();
  expect(editor.project()).toMatchObject({
    status: "retrySave",
    notice: null,
    error: expect.stringMatching(/unknown/),
  });
  expect(project).toHaveBeenCalledOnce();
  const warning = editor.project().error;
  await editor.play();
  expect(editor.project().error).toBe(warning);
  expect(editor.playback().message).toContain("Save result is unknown");
  expect(port.preview).not.toHaveBeenCalled();
  const first = project.mock.calls[0]?.[0];
  expect(first).toMatchObject({
    action: "save",
    session: "test-a",
    revision: "0",
    operation: expect.stringMatching(/^[0-9a-f]{32}$/),
  });

  await editor.perform({ do: "digit", digit: 0 });
  expect(port.submit).not.toHaveBeenCalled();
  await editor.openProject("2");
  expect(project).toHaveBeenCalledOnce();

  await editor.saveProject();
  expect(editor.project()).toMatchObject({ status: "retrySave", notice: null });
  await editor.saveProject();
  expect(project.mock.calls).toEqual([[first], [first], [first]]);
  expect(editor.project()).toMatchObject({ status: "ready", notice: { text: "Project 1 saved." }, error: null });
  expect(editor.state()?.page.project).toEqual(clean);
  expect(editor.state()?.page.score).toBe(initial.score);
});

test("adoption refusal stays scratch, and fenced storage can be deliberately left for recovery", async () => {
  const initial = score();
  const adopted = { ...initial, project: { id: "1", dirty: true } };
  const blank = score("test-b");
  const project = vi.fn<NonNullable<SessionPort["project"]>>();
  project
    .mockRejectedValueOnce(new CallError("projectCreationFailed", "Creation failed. Stored artifacts were preserved."))
    .mockRejectedValueOnce(new CallError("projectUncertain", "The writer could not confirm the stored result."))
    .mockResolvedValueOnce({ kind: "opened", id: null, page: blank });
  const read = vi.fn<SessionPort["read"]>().mockResolvedValueOnce(initial).mockResolvedValueOnce(adopted);
  const preview = vi.fn();
  const editor = new Editor({ ...portFor(initial), read, project, preview });
  await editor.open("guitar");
  await editor.saveProject();

  expect(editor.state()?.page.project).toBeUndefined();
  expect(editor.project()).toMatchObject({ status: "ready", notice: null, error: expect.stringMatching(/artifacts/) });
  await editor.perform({ do: "digit", digit: 2 });
  expect(editor.state()?.typed).toBe("2");
  await editor.perform({ do: "cancel" });

  await editor.saveProject();
  expect(editor.state()?.page.project).toEqual(adopted.project);
  expect(editor.project()).toMatchObject({ status: "uncertain", notice: null });
  const warning = editor.project().error;
  await editor.play();
  expect(editor.project().error).toBe(warning);
  expect(editor.playback().message).toContain("storage is uncertain");
  expect(preview).not.toHaveBeenCalled();
  await editor.closeProject();
  expect(project).toHaveBeenCalledTimes(2);
  await editor.leaveUncertainProject();
  expect(project).toHaveBeenLastCalledWith({ action: "leaveUncertain", session: "test-a", revision: "0" });
  expect(editor.state()?.page).toBe(blank);
  expect(editor.project().status).toBe("ready");
});

test("dirty projects refuse replacement, Cancel stays, and a failed Save cannot close", async () => {
  const dirty = { ...score(), project: { id: "1", dirty: true } };
  const project = vi.fn<NonNullable<SessionPort["project"]>>();
  project.mockRejectedValueOnce(new CallError("projectSaveRefused", "Storage is full. Free space to save."));
  const open = vi.fn<SessionPort["open"]>().mockResolvedValueOnce(dirty);
  const editor = new Editor({ ...portFor(dirty), project, open });
  await editor.open("guitar");
  await editor.openProject("2");
  expect(editor.project().error).toMatch(/Save or Close/);
  await expect(editor.open("piano")).rejects.toThrow(/Save or Close/);
  expect(() => editor.requireIdleForImport(true)).toThrow(/Save or Close/);
  expect(() => editor.requireIdleForImport()).not.toThrow();
  expect(open).toHaveBeenCalledOnce();
  expect(project).not.toHaveBeenCalled();

  await editor.closeProject();
  expect(editor.project().prompt?.kind).toBe("close");
  await editor.resolveClose("cancel");
  expect(editor.project().prompt).toBeNull();
  expect(editor.state()?.page).toBe(dirty);
  expect(project).not.toHaveBeenCalled();

  await editor.closeProject();
  await editor.resolveClose("save");
  expect(project).toHaveBeenCalledOnce();
  expect(project.mock.calls[0]?.[0].action).toBe("save");
  expect(editor.project()).toMatchObject({ notice: null, error: "Storage is full. Free space to save." });
  expect(editor.state()?.page.project?.dirty).toBe(true);
});

test("a malformed Open reply and a cancelled or consumed recovery offer leave the current page alone", async () => {
  const scratch = score();
  const offer = { kind: "recovery", id: "7", token: "offer-a", hasSaved: true } as const;
  const project = vi.fn<NonNullable<SessionPort["project"]>>();
  project
    .mockResolvedValueOnce({ kind: "opened", id: "7", page: scratch })
    .mockResolvedValueOnce(offer)
    .mockResolvedValueOnce({ kind: "cancelled" })
    .mockResolvedValueOnce({ ...offer, token: "offer-b" })
    .mockRejectedValueOnce(
      new CallError("recoveryDiscardedOpenFailed", "Recovery was discarded, but the saved side is busy."),
    );
  const editor = new Editor({ ...portFor(scratch), project });
  await editor.open("guitar");

  await editor.openProject("7");
  expect(editor.state()?.page).toBe(scratch);
  expect(editor.project().error).toMatch(/fresh score/);
  await editor.openProject("7");
  expect(editor.project().prompt).toEqual({ kind: "recovery", offer });
  await editor.resolveRecovery("dismiss");
  expect(editor.state()?.page).toBe(scratch);
  expect(project).toHaveBeenLastCalledWith({
    action: "dismiss",
    id: "7",
    token: "offer-a",
    session: "test-a",
    revision: "0",
  });
  expect(editor.project().prompt).toBeNull();

  await editor.openProject("7");
  await editor.resolveRecovery("discardRecovery");
  expect(editor.state()?.page).toBe(scratch);
  expect(editor.project()).toMatchObject({ prompt: null, error: expect.stringContaining("was discarded") });
  await editor.resolveRecovery("discardRecovery");
  expect(project.mock.calls.filter(([call]) => call.action === "discardRecovery")).toHaveLength(1);
});

test.each(["unavailable library", "dirty Open"])("Play replaces an obsolete %s error", async (failure) => {
  const page = score();
  const dirty = { ...page, project: { id: "1", dirty: true } };
  const initial = failure === "dirty Open" ? dirty : page;
  const project = vi.fn<NonNullable<SessionPort["project"]>>();
  project.mockRejectedValue(new CallError("projectCreationFailed", "The local project library is unavailable."));
  const play = vi.fn();
  const editor = new Editor({ ...portFor(initial), preview: vi.fn(), project }, (_prepare, changed) => ({
    play: async () => {
      play();
      changed(playing);
    },
    dispose: () => {},
  }));
  await editor.open("guitar");
  if (failure === "dirty Open") await editor.openProject("2");
  else await editor.saveProject();
  expect(editor.project().error).toBeTruthy();

  await editor.perform({ do: "digit", digit: 2 });
  await editor.play();
  expect(editor.project().error).toBeNull();
  expect(editor.playback().message).toMatch(/finish the fret/);
  expect(editor.state()?.typed).toBe("2");
  expect(play).not.toHaveBeenCalled();

  await editor.perform({ do: "cancel" });
  const launched = editor.play();
  expect(play).toHaveBeenCalledOnce();
  await launched;
  expect(editor.playback()).toEqual({ ...playing, loop: false, speed: 100, countIn: false, metronome: false });
  expect(editor.project().error).toBeNull();

  await editor.saveProject();
  expect(editor.project().error).toBe("The local project library is unavailable.");
});

test("List coalesces requests and allows typing, clicking and changing duration without awaiting its reply", async () => {
  const held = deferred<ProjectResult>();
  const entered = deferred<void>();
  const initial = score();
  const project = vi.fn(async () => {
    entered.resolve();
    return held.promise;
  });
  const read = vi.fn(async () => initial);
  const port = { ...portFor(initial), read, project };
  const editor = new Editor(port);
  await editor.open("guitar");

  const listing = editor.listProjects();
  expect(editor.listProjects()).toBe(listing);
  await entered.promise;
  expect(project).toHaveBeenCalledExactlyOnceWith({ action: "list", session: "test-a", revision: "0" });
  expect(editor.project()).toMatchObject({ listing: true, busy: false });

  await editor.perform({ do: "digit", digit: 2 });
  expect(editor.state()?.typed).toBe("2");
  await editor.perform({ do: "cancel" });
  await editor.perform({
    do: "click",
    click: {
      score: initial.score,
      view: "staff",
      staff: "staff",
      measure: "bar",
      onset: "0",
      inside: null,
      string: null,
      place: null,
      note: null,
    },
  });
  expect(editor.state()?.view).toBe("staff");
  await editor.perform({ do: "base", base: "half" });
  expect(editor.state()?.step.base).toBe("half");
  expect(read).toHaveBeenCalledExactlyOnceWith(
    "test-a",
    expect.objectContaining({ step: { base: "half", dots: 0, tuplet: null } }),
  );
  expect(port.submit).not.toHaveBeenCalled();

  held.resolve({ kind: "list", ids: ["2"] });
  await listing;
  expect(editor.project()).toMatchObject({ ids: ["2"], busy: false, listing: false });
});

test("a late list cannot publish over a Save or stop the next lookup", async () => {
  const old = deferred<ProjectResult>();
  const next = deferred<ProjectResult>();
  const entered = deferred<void>();
  const saved = { id: "1", dirty: false };
  const project = vi.fn<NonNullable<SessionPort["project"]>>();
  project
    .mockImplementationOnce(() => {
      entered.resolve();
      return old.promise;
    })
    .mockResolvedValueOnce({ kind: "saved", project: saved, version: "a".repeat(48) })
    .mockImplementationOnce(() => next.promise);
  const editor = new Editor({ ...portFor(), project });
  await editor.open("guitar");
  const oldLookup = editor.listProjects();
  await entered.promise;
  await editor.saveProject();
  expect(editor.state()?.page.project).toEqual(saved);
  const newLookup = editor.listProjects();

  old.resolve({ kind: "list", ids: ["71"] });
  await oldLookup;
  expect(editor.project()).toMatchObject({
    listing: true,
    ids: null,
    error: null,
    notice: { text: "Project 1 saved." },
  });
  next.resolve({ kind: "list", ids: ["1"] });
  await newLookup;
  expect(editor.project()).toMatchObject({ listing: false, ids: ["1"] });
});

test.each(["replace score", "edit score", "close project", "open recovery"])(
  "a late list failure cannot change %s",
  async (action) => {
    const held = deferred<ProjectResult>();
    const entered = deferred<void>();
    const current = action === "close project" ? { ...score(), project: { id: "1", dirty: true } } : score();
    const next = score("test-b");
    const edited = score("test-a", "1");
    const open = vi.fn<SessionPort["open"]>().mockResolvedValueOnce(current).mockResolvedValueOnce(next);
    const project = vi.fn<NonNullable<SessionPort["project"]>>();
    project
      .mockImplementationOnce(() => {
        entered.resolve();
        return held.promise;
      })
      .mockResolvedValueOnce({ kind: "recovery", id: "9", token: "offer", hasSaved: true });
    const submit: SessionPort["submit"] = async ({ operation }) => ({
      reply: {
        result: "done",
        operation,
        revision: "1",
        change: { kind: "edited", transaction: "transaction", notes: [], events: [] },
      },
      page: { ...edited, lastOperation: operation, canUndo: true },
    });
    const editor = new Editor({ ...portFor(current), project, open, submit });
    await editor.open("guitar");
    const listing = editor.listProjects();
    await entered.promise;

    if (action === "replace score") {
      await editor.open("piano");
      expect(editor.state()?.page).toBe(next);
    } else if (action === "edit score") {
      await editor.perform({ do: "digit", digit: 0 });
      expect(editor.state()?.page.score).toBe(edited.score);
    } else if (action === "close project") {
      await editor.closeProject();
      expect(editor.project().prompt?.kind).toBe("close");
    } else {
      await editor.openProject("9");
      expect(editor.project().prompt?.kind).toBe("recovery");
    }
    const state = editor.state();
    const flow = editor.project();
    expect(flow.listing).toBe(false);
    held.reject(new Error("Late failure"));
    await listing;
    expect(editor.project()).toBe(flow);
    expect(editor.state()).toBe(state);
  },
);

test("a Play failure stays visible when a later-started library lookup replies late", async () => {
  const ready = deferred<void>();
  const held = deferred<ProjectResult>();
  const entered = deferred<void>();
  const project = vi.fn(async () => {
    entered.resolve();
    return held.promise;
  });
  const editor = new Editor({ ...portFor(), project, preview: vi.fn() }, (_prepare, changed) => ({
    play: async () => {
      changed(starting);
      await ready.promise;
      changed({ ...starting, phase: "error", message: "There are no sounding notes." });
    },
    dispose: () => {},
  }));
  await editor.open("guitar");
  const playing = editor.play();
  const listing = editor.listProjects();
  await entered.promise;
  ready.resolve();
  await playing;
  expect(editor.project().listing).toBe(false);

  held.reject(new Error("Late library error"));
  await listing;
  expect(editor.project().error).toBeNull();
  expect(editor.playback().message).toBe("There are no sounding notes.");
});

test("the library request has a deadline and a late reply cannot appear after timeout", async () => {
  const held = deferred<ProjectResult>();
  const project = vi.fn<NonNullable<SessionPort["project"]>>();
  project.mockReturnValueOnce(held.promise).mockResolvedValueOnce({ kind: "list", ids: ["2"] });
  const editor = new Editor({ ...portFor(), project });
  await editor.open("guitar");

  vi.useFakeTimers();
  try {
    const listing = editor.listProjects();
    await vi.advanceTimersByTimeAsync(5000);
    await listing;
    expect(editor.project()).toMatchObject({
      listing: false,
      ids: null,
      error: expect.stringMatching(/did not arrive/),
    });
    held.resolve({ kind: "list", ids: ["6"] });
    await editor.listProjects();
    expect(editor.project()).toMatchObject({ listing: false, ids: ["2"], error: null });
  } finally {
    vi.useRealTimers();
  }
});

test("an active Save explains a blocked score gesture and never replays it", async () => {
  const held = deferred<ProjectResult>();
  const entered = deferred<void>();
  const project = vi.fn(async () => {
    entered.resolve();
    return held.promise;
  });
  const port = { ...portFor(), project };
  const editor = new Editor(port);
  await editor.open("guitar");
  const saving = editor.saveProject();
  await entered.promise;
  const input = editor.perform({ do: "digit", digit: 0 });
  expect(editor.state()?.problem?.message).toMatch(/current project action.*try the score input again/);
  held.resolve({ kind: "saved", project: { id: "1", dirty: false }, version: "a".repeat(48) });
  await Promise.all([saving, input]);
  expect(port.submit).not.toHaveBeenCalled();
  expect(editor.state()?.typed).toBe("");
  await editor.perform({ do: "digit", digit: 2 });
  expect(editor.state()?.typed).toBe("2");
});

test("the Save shortcut honors both platforms, non-Latin physical S, Latin layouts and modifiers", () => {
  const key = {
    key: "s",
    code: "KeyS",
    ctrlKey: true,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    isComposing: false,
  };
  const mac = { ...key, ctrlKey: false, metaKey: true };
  expect(isSaveShortcut(key, false)).toBe(true);
  expect(isSaveShortcut(mac, true)).toBe(true);
  expect(isSaveShortcut({ ...key, key: "ы" }, false)).toBe(true);
  expect(isSaveShortcut({ ...mac, key: "σ" }, true)).toBe(true);
  expect(isSaveShortcut({ ...key, key: "s", code: "KeyQ" }, false)).toBe(true);
  expect(isSaveShortcut({ ...key, key: "q" }, false)).toBe(false);
  expect(isSaveShortcut({ ...key, key: "ы", code: "KeyR" }, false)).toBe(false);
  expect(isSaveShortcut({ ...key, altKey: true }, false)).toBe(false);
  expect(isSaveShortcut({ ...mac, shiftKey: true }, true)).toBe(false);
  expect(isSaveShortcut(key, true)).toBe(false);
  expect(isSaveShortcut(mac, false)).toBe(false);
  expect(isSaveShortcut({ ...key, metaKey: true }, false)).toBe(false);
  expect(isSaveShortcut({ ...key, isComposing: true }, false)).toBe(false);
});

test("the failure of a preparing Play replaces a settled library error and allows the next library error", async () => {
  const failure = deferred<string>();
  const project = vi.fn<NonNullable<SessionPort["project"]>>();
  project.mockRejectedValueOnce(new Error("No local library")).mockRejectedValueOnce(new Error("The library is busy"));
  const editor = new Editor({ ...portFor(), project, preview: vi.fn() }, (_prepare, changed) => ({
    play: async () => {
      changed(starting);
      const message = await failure.promise;
      changed({ ...starting, phase: "error", message });
    },
    dispose: () => {},
  }));
  await editor.open("guitar");
  const active = editor.play();
  await editor.listProjects();
  expect(editor.project()).toMatchObject({ status: "ready", listing: false, error: "No local library" });

  await editor.perform({ do: "digit", digit: 2 });
  const state = editor.state();
  failure.resolve("The preview instrument failed during preparation.");
  await active;
  expect(editor.project().error).toBeNull();
  expect(editor.playback().message).toBe("The preview instrument failed during preparation.");
  expect(editor.state()).toBe(state);
  expect(state?.typed).toBe("2");

  await editor.listProjects();
  expect(editor.project().error).toBe("The library is busy");
  editor.toggleLoop();
  expect(editor.project().error).toBe("The library is busy");
});

test.each(["closedSession", "sessionUnavailable", "staleRevision", "badRevision"])(
  "an unknown Save stays frozen when a later retry receives %s",
  async (reason) => {
    const dirty = { ...score("test-a", "7"), project: { id: "1", dirty: true } };
    const read = vi.fn<SessionPort["read"]>();
    read.mockResolvedValueOnce(dirty).mockResolvedValue({ ...dirty, project: { id: "1", dirty: false } });
    const project = vi.fn<NonNullable<SessionPort["project"]>>();
    project.mockRejectedValueOnce(new Error("The Save reply was lost."));
    project.mockRejectedValue(new CallError(reason, "The original request scope is unavailable."));
    const open = vi.fn<SessionPort["open"]>().mockResolvedValue(dirty);
    const port = { ...portFor(dirty), read, project, open, preview: vi.fn() };
    const editor = new Editor(port);
    await editor.open("guitar");
    await editor.saveProject();
    expect(editor.project().status).toBe("retrySave");
    const confirmed = editor.state();

    await editor.saveProject();
    const warning = editor.project().error;
    expect(editor.project()).toMatchObject({
      status: "retrySave",
      notice: null,
      error: expect.stringMatching(/unknown/),
    });
    expect(warning).toMatch(/reopen.*new window.*restart/i);
    expect(editor.state()).toBe(confirmed);
    expect(editor.state()?.page.project).toEqual({ id: "1", dirty: true });
    expect(read).toHaveBeenCalledOnce();

    await editor.openProject("2");
    await editor.closeProject();
    await expect(editor.open("piano")).rejects.toThrow(/Save result is unknown/);
    await editor.perform({ do: "digit", digit: 0 });
    await editor.play();
    await editor.listProjects();
    expect(editor.project().error).toBe(warning);
    expect(open).toHaveBeenCalledOnce();
    expect(port.submit).not.toHaveBeenCalled();
    expect(port.preview).not.toHaveBeenCalled();
    expect(project).toHaveBeenCalledTimes(2);

    await editor.saveProject();
    const original = project.mock.calls[0]?.[0];
    expect(original).toMatchObject({ action: "save", session: "test-a", revision: "7" });
    expect(project.mock.calls).toEqual([[original], [original], [original]]);
    expect(editor.project()).toMatchObject({ status: "retrySave", error: warning });
    expect(read).toHaveBeenCalledOnce();
  },
);

test.each([
  { reason: "projectSaveRefused", status: "ready" },
  { reason: "projectUncertain", status: "uncertain" },
])("an authenticated $reason reply resolves what the editor can do next", async ({ reason, status }) => {
  const dirty = { ...score(), project: { id: "1", dirty: true } };
  const error = "Storage could not complete the Save.";
  const project = vi.fn<NonNullable<SessionPort["project"]>>();
  project
    .mockRejectedValueOnce(new Error("The Save reply was lost."))
    .mockRejectedValueOnce(new CallError(reason, error));
  const read = vi.fn<SessionPort["read"]>().mockResolvedValue(dirty);
  const editor = new Editor({ ...portFor(dirty), read, project });
  await editor.open("guitar");
  await editor.saveProject();
  const states: string[] = [];
  const unsubscribe = editor.subscribe(() => states.push(editor.project().status));
  await editor.saveProject();
  unsubscribe();

  const original = project.mock.calls[0]?.[0];
  expect(project.mock.calls).toEqual([[original], [original]]);
  expect(read).toHaveBeenCalledTimes(2);
  expect(editor.project()).toMatchObject({ status, error, notice: null });
  if (status === "uncertain") expect(states).not.toContain("ready");
  expect(editor.state()?.page.project?.dirty).toBe(true);
});
