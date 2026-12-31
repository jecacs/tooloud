import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { validScoreTransitions } from "@too-loud/notation-adapter";
import { afterEach, expect, test, vi } from "vitest";
import {
  currentCell,
  currentStop,
  Editor,
  type RepeatTool,
  selectedNote,
  transitionSelection,
} from "../src/editor/editor.ts";
import { PlaybackFollow } from "../src/editor/follow.ts";
import { validProjectedPage } from "../src/editor/restore-version.ts";
import { CallError } from "../src/session/port.ts";
import { type Page, PROJECT_REPLY_MS, type SessionPort, type Submitted } from "../src/session/protocol.ts";
import { deferred, enterFret, operation, requestFor, startManagedRust, state } from "./guitar-test.ts";
import { startRust } from "./rust.ts";

/** A controlled transport strips the signed extent while changing to a passive page. */
function followPage(first: number, measureCount: number): Page {
  const measures = Array.from({ length: 16 }, (_, index) => {
    const number = first + index;
    return { number, measure: `s1m${number}`, meter: { beats: 4, unit: 4 } };
  });
  return {
    score: {
      session: "s1",
      revision: "1",
      measureCount,
      measures,
      parts: [
        {
          part: "s1p1",
          instrument: { kind: "pitched" },
          staves: [
            {
              staff: "s1s1",
              bars: measures.map(({ measure }) => ({
                measure,
                clef: "treble",
                writtenKey: 0,
                ladder: [],
                voices: [{ voice: 1, cells: [] }],
              })),
            },
          ],
        },
      ],
      nonlinearForm: "repeat",
      tieEditingUnavailable: true,
    },
    lastOperation: null,
    staff: "s1s1",
    voice: 1,
    stops: [],
    caret: 0,
    canUndo: true,
    canRedo: false,
  };
}

test.each([
  [20, 5],
  [32, 17],
] as const)(
  "passive Follow refuses a missing repeat extent (%i bars, new page starts at %i) and can resume the same playback",
  async (measureCount, first) => {
    const section = { kind: "alternate", start: 15, first: 16, second: 17, last: 18 } as const;
    const page = followPage(1, measureCount);
    const source = { ...page, score: { ...page.score, repeatSections: [section] } };
    const editor = { page: source, step: { base: "quarter", dots: 0, tuplet: null } } as const;
    const shifted = followPage(first, measureCount);
    const valid = { ...shifted, score: { ...shifted.score, repeatSections: [section] } };
    const other: Page = { ...shifted, score: { ...shifted.score, nonlinearForm: "other" } };
    const read = vi
      .fn<SessionPort["read"]>()
      .mockResolvedValueOnce(shifted)
      .mockResolvedValueOnce(other)
      .mockResolvedValue(valid);
    const follow = new PlaybackFollow({ read }, 16);
    try {
      follow.update(1, editor, 17, []);
      await expect.poll(() => follow.snapshot()?.enabled).toBe(false);
      expect(follow.snapshot()).toMatchObject({ owner: 1, page: null });
      expect(read).toHaveBeenCalledTimes(1);
      expect(follow.setEnabled(true)).toBe(true);
      follow.update(1, editor, 17, []);
      await expect.poll(() => follow.snapshot()?.enabled).toBe(false);
      expect(follow.snapshot()?.page).toBeNull();
      expect(read).toHaveBeenCalledTimes(2);
      expect(follow.setEnabled(true)).toBe(true);
      follow.update(1, editor, 17, []);
      await expect.poll(() => follow.snapshot()?.page?.score?.repeatSections).toEqual([section]);
      expect(follow.snapshot()?.page?.score?.repeatEditing).toBeUndefined();
      const visit = follow.snapshot()?.page?.id;
      follow.update(1, editor, 15, []);
      expect(follow.snapshot()?.page).toBeNull();
      follow.update(1, editor, 17, []);
      await expect.poll(() => follow.snapshot()?.page?.score?.repeatSections).toEqual([section]);
      expect(follow.snapshot()?.page?.id).toBeGreaterThan(visit ?? 0);
      expect(editor.page).toBe(source);
    } finally {
      follow.update(null, null, null, []);
    }
  },
);

const placed = () => true;
const alternate = { kind: "alternate", start: 1, first: 2, second: 3, last: 3 } as const;
const counted = { kind: "counted", start: 1, end: 1, times: 3 } as const;
const processes: ReturnType<typeof startRust>[] = [];
afterEach(() => {
  vi.useRealTimers();
  for (const process of processes.splice(0)) process.end();
});

function rustPort() {
  const port = startRust();
  processes.push(port);
  return port;
}

function draft(editor: Editor, tool: RepeatTool = "repeatStart") {
  const basis = editor.beginRepeat(state(editor), tool, placed);
  if (!basis) throw new Error("The repeat draft did not open.");
  return basis;
}

test("an overlapping repeat is a definite Host refusal after empty Redo", async () => {
  const port = rustPort();
  const submit = vi.fn(port.submit);
  const editor = new Editor({ ...port, submit });
  await editor.open("guitar");
  await enterFret(editor, 0);
  const original = draft(editor);
  expect(await editor.applyRepeat(original, counted, placed)).toEqual({ kind: "applied" });
  expect(editor.finishRepeat(original)).toBe(true);
  await editor.perform({ do: "goto", bar: 2 });
  await editor.perform({ do: "redo" });
  const before = state(editor);
  expect(before.page.clipboard).toBeNull();
  const overlap = draft(editor);
  expect(overlap.existing).toBeNull();
  submit.mockClear();
  expect(await editor.applyRepeat(overlap, { ...counted, end: 2 }, placed)).toEqual({
    kind: "refused",
    message: "Choose a span that does not overlap another repeat section.",
  });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(state(editor).page).toBe(before.page);
  expect(currentStop(state(editor))).toEqual(currentStop(before));
  expect(editor.finishRepeat(overlap)).toBe(true);
  await editor.perform({ do: "undo" });
  expect(state(editor).page.score.repeatSections).toBeUndefined();
  expect(state(editor).page.canUndo).toBe(true);
});

test("a verified repeat can be recovered from a Host read after an empty Redo and lost receipts", async () => {
  const port = rustPort();
  const submit = vi.fn(port.submit);
  const editor = new Editor({ ...port, submit });
  await editor.open("guitar");
  await editor.perform({ do: "redo" });
  const before = state(editor);
  expect(before.page.clipboard).toBeNull();
  const basis = draft(editor);
  submit.mockClear();
  submit.mockImplementation(async (...args) => {
    await port.submit(...args);
    throw new Error("The repeat acknowledgement was lost.");
  });
  expect(await editor.applyRepeat(basis, counted, placed)).toEqual({ kind: "applied" });
  expect(submit).toHaveBeenCalledTimes(2);
  expect(submit.mock.calls[0]).toEqual(submit.mock.calls[1]);
  expect(editor.finishRepeat(basis)).toBe(true);
  expect(state(editor).page.clipboard).toBeUndefined();
  expect(state(editor).page.score.revision).toBe(String(BigInt(before.page.score.revision) + 1n));
  expect(state(editor).page.score.repeatSections).toEqual([counted]);
  expect(currentStop(state(editor))).toEqual(currentStop(before));
});

test("an alternate repeat changes one revision and keeps the selected written tone through Undo, Redo and clear", async () => {
  const port = rustPort();
  const submit = vi.fn(port.submit);
  const editor = new Editor({ ...port, submit });
  await editor.open("guitar");
  await enterFret(editor, 3);
  const original = state(editor);
  const tone = selectedNote(original);
  expect(tone?.stop?.fret).toBe(3);
  const basis = draft(editor, "repeatEnd");
  expect(basis).toMatchObject({ number: 1, tool: "repeatEnd", existing: null });
  submit.mockClear();
  expect(await editor.applyRepeat(basis, alternate, placed)).toEqual({ kind: "applied" });
  expect(editor.finishRepeat(basis)).toBe(true);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(submit.mock.calls[0]?.[0]).toMatchObject({
    session: original.page.score.session,
    expected: original.page.score.revision,
    action: {
      do: "edit",
      edits: [
        {
          do: "setRepeatSection",
          staff: original.page.staff,
          at: { measure: currentStop(original).measure, number: 1 },
          section: alternate,
        },
      ],
    },
  });
  expect(state(editor).page.score).toMatchObject({ repeatSections: [alternate], nonlinearForm: "repeat" });
  expect(selectedNote(state(editor))).toEqual(tone);
  expect(currentStop(state(editor))).toEqual(currentStop(original));
  expect(editor.structureAvailable()).toBe(false);
  expect(editor.barContextAvailable()).toBe(false);
  expect(editor.voiceAvailable()).toBe(true);
  await editor.bars("delete");
  expect(submit).toHaveBeenCalledTimes(1);

  await editor.perform({ do: "undo" });
  expect(state(editor).page.score.repeatSections).toBeUndefined();
  expect(editor.structureAvailable()).toBe(true);
  await editor.perform({ do: "redo" });
  expect(state(editor).page.score.repeatSections).toEqual([alternate]);
  await editor.perform({ do: "goto", bar: 2 });
  const marked = draft(editor, "ending");
  expect(marked.existing).toEqual(alternate);
  expect(Object.isFrozen(marked.existing)).toBe(true);
  submit.mockClear();
  expect(await editor.applyRepeat(marked, alternate, placed)).toMatchObject({
    kind: "refused",
    message: expect.stringContaining("unchanged"),
  });
  expect(await editor.applyRepeat(marked, counted, placed)).toMatchObject({
    kind: "refused",
    message: expect.stringContaining("bar 2"),
  });
  expect(submit).not.toHaveBeenCalled();
  expect(await editor.applyRepeat(marked, "off", placed)).toEqual({ kind: "applied" });
  expect(editor.finishRepeat(marked)).toBe(true);
  expect(submit.mock.calls[0]?.[0].action).toMatchObject({ edits: [{ replace: 1, section: "off" }] });
  expect(state(editor).page.score.nonlinearForm).toBeUndefined();
  expect(state(editor).page.score.repeatSections).toBeUndefined();
  expect(currentStop(state(editor)).number).toBe(2);
  expect(editor.barContextAvailable()).toBe(true);
});

test("a shifted editing window keeps clipped extents and global gates at the same revision", async () => {
  const port = rustPort();
  let omit = false;
  const editor = new Editor({
    ...port,
    read: async (...args) => {
      const page = await port.read(...args);
      if (!omit) return page;
      const { repeatSections: _sections, ...score } = page.score;
      return { ...page, score };
    },
  });
  await editor.open("guitarDuo");
  await editor.perform({ do: "goto", bar: 16 });
  const section = { kind: "alternate", start: 15, first: 16, second: 17, last: 18 } as const;
  const basis = draft(editor);
  expect(await editor.applyRepeat(basis, section, placed)).toEqual({ kind: "applied" });
  expect(editor.finishRepeat(basis)).toBe(true);
  const original = state(editor);
  expect(original.page.score.measures[0]?.number).toBe(1);
  omit = true;
  await editor.perform({ do: "goto", bar: 17 });
  expect(state(editor).page).toBe(original.page);
  expect(currentStop(state(editor)).number).toBe(16);
  omit = false;
  await editor.perform({ do: "goto", bar: 17 });
  expect(state(editor).page.score.measures[0]?.number).toBe(5);
  expect(state(editor).page.score.repeatSections).toEqual([section]);
  expect(currentStop(state(editor)).number).toBe(17);
  expect(editor.structureAvailable()).toBe(false);
  const current = draft(editor, "ending");
  expect(current.existing).toEqual(section);
  expect(editor.finishRepeat(current)).toBe(true);
});

test("outside the repeat's visible window, bar and structure mutations stay unavailable while note and section tools work", async () => {
  const port = rustPort();
  const submit = vi.fn(port.submit);
  let omitNonlinear = false;
  const editor = new Editor({
    ...port,
    submit,
    async read(...args) {
      const page = await port.read(...args);
      if (!omitNonlinear) return page;
      const { nonlinearForm: _nonlinear, ...score } = page.score;
      return { ...page, score };
    },
  });
  await editor.open("longGuitar");
  const basis = draft(editor);
  expect(await editor.applyRepeat(basis, counted, placed)).toEqual({ kind: "applied" });
  expect(editor.finishRepeat(basis)).toBe(true);
  const marked = state(editor);
  omitNonlinear = true;
  await editor.perform({ do: "goto", bar: 17 });
  expect(state(editor).page).toBe(marked.page);
  omitNonlinear = false;
  await editor.perform({ do: "goto", bar: 17 });
  const outside = state(editor);
  expect(currentStop(outside).number).toBe(17);
  expect(outside.page.score.repeatSections).toBeUndefined();
  expect(outside.page.score).toMatchObject({ repeatEditing: true, nonlinearForm: "repeat" });
  expect(editor.structureAvailable()).toBe(false);
  expect(editor.barContextAvailable()).toBe(false);
  expect(editor.sectionAvailable()).toBe(true);
  expect(editor.repeatAvailable()).toBe(true);
  expect(editor.voiceAvailable()).toBe(true);
  submit.mockClear();
  await editor.bars("copy");
  expect(submit).not.toHaveBeenCalled();
  await enterFret(editor, 4);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(selectedNote(state(editor))?.stop?.fret).toBe(4);
});

test("stale geometry, typed fret and a range keep Repeat closed and preserve local input", async () => {
  const port = rustPort();
  const submit = vi.fn(port.submit);
  const editor = new Editor({ ...port, submit });
  await editor.open("guitar");
  expect(editor.beginRepeat(state(editor), "repeatStart", () => false)).toBeNull();
  const basis = draft(editor);
  let placedNow = true;
  const applied = editor.applyRepeat(basis, counted, () => placedNow);
  placedNow = false;
  expect(await applied).toMatchObject({ kind: "conflict" });
  expect(editor.finishRepeat(basis)).toBe(true);
  await editor.perform({ do: "extendBars", by: 1 });
  const range = state(editor).range;
  expect(range?.kind).toBe("bars");
  expect(editor.repeatAvailable()).toBe(false);
  expect(editor.beginRepeat(state(editor), "repeatEnd", placed)).toBeNull();
  expect(state(editor).range).toBe(range);
  editor.clearRange();
  await editor.perform({ do: "digit", digit: 1 });
  expect(editor.repeatAvailable()).toBe(false);
  expect(editor.beginRepeat(state(editor), "ending", placed)).toBeNull();
  expect(state(editor).typed).toBe("1");
  expect(submit).not.toHaveBeenCalled();
});

test("the immutable operation and both clipboards survive a timed-out Apply and late acknowledgement", async () => {
  const port = rustPort();
  const submit = vi.fn(port.submit);
  const read = vi.fn(port.read);
  const editor = new Editor({ ...port, submit, read });
  await editor.open("guitar");
  await enterFret(editor, 3);
  await editor.bars("copy");
  await editor.perform({ do: "extendBeats", by: 1 });
  await editor.passage("copy");
  editor.clearRange();
  const original = state(editor);
  expect(original.page.clipboard?.count).toBe(1);
  expect(editor.hasPassageClipboard()).toBe(true);
  const basis = draft(editor);
  const late = deferred<Submitted>();
  submit.mockClear();
  submit.mockReturnValueOnce(late.promise).mockRejectedValue(new CallError("badCall", "The retry answer was refused."));
  read.mockResolvedValue(original.page);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const choice = { ...counted, times: Number(counted.times) };
  const applying = editor.applyRepeat(basis, choice, placed);
  choice.times = 255;
  await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS + 1);
  expect(await applying).toMatchObject({ kind: "uncertain" });
  expect(editor.finishRepeat(basis)).toBe(false);
  expect(await editor.checkRepeat(basis)).toMatchObject({ kind: "uncertain" });
  const sent = submit.mock.calls[0];
  if (!sent) throw new Error("Missing repeat operation.");
  expect(sent[0].action).toMatchObject({ edits: [{ section: counted }] });
  for (const [intent, request] of submit.mock.calls) {
    expect(intent).toBe(sent[0]);
    expect(request).toBe(sent[1]);
  }
  read.mockImplementation(port.read);
  late.resolve(await port.submit(...sent));
  await Promise.resolve();
  expect(await editor.checkRepeat(basis)).toEqual({ kind: "applied" });
  expect(editor.finishRepeat(basis)).toBe(true);
  expect(state(editor).page.clipboard).toEqual(original.page.clipboard);
  expect(editor.hasPassageClipboard()).toBe(true);
});

test("a valid historical receipt with a malformed page resolves only through a checked newer read", async () => {
  const port = rustPort();
  const submit = vi.fn(port.submit);
  const editor = new Editor({ ...port, submit });
  await editor.open("guitar");
  const basis = draft(editor);
  submit.mockImplementation(async (intent, request) => {
    const accepted = await port.submit(intent, request);
    if (accepted.page.score.revision === "1") {
      await port.submit(
        {
          session: intent.session,
          expected: "1",
          operation: operation(),
          action: { do: "undo" },
        },
        request,
      );
    }
    const latest = await port.read(intent.session, request);
    return { ...accepted, page: { ...latest, score: { ...latest.score, repeatSections: [] } } };
  });
  expect(await editor.applyRepeat(basis, alternate, placed)).toMatchObject({ kind: "conflict" });
  expect(editor.finishRepeat(basis)).toBe(true);
  expect(state(editor).page.score.revision).toBe("2");
  expect(state(editor).page.score.repeatSections).toBeUndefined();
  expect(state(editor).page.canRedo).toBe(true);
});

test("a blocked activation cannot dispatch and an unknown managed result keeps Close protected", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-repeat-editor-"));
  const port = startManagedRust(library);
  try {
    let activation: number | undefined = 1;
    const submit = vi.fn(port.submit);
    const editor = new Editor({ ...port, submit }, undefined, {
      activationOf: () => activation,
      opened: () => {},
      existing: async () => {},
    });
    await editor.open("guitar");
    const old = draft(editor);
    activation = undefined;
    expect(await editor.applyRepeat(old, counted, placed)).toMatchObject({ kind: "conflict" });
    expect(submit).not.toHaveBeenCalled();
    expect(editor.finishRepeat(old)).toBe(true);
    activation = 2;
    const basis = draft(editor);
    const wait = deferred<Submitted>();
    const started = deferred<void>();
    submit.mockImplementationOnce(() => {
      started.resolve();
      return wait.promise;
    });
    const applying = editor.applyRepeat(basis, counted, placed);
    await started.promise;
    expect(editor.finishRepeat(basis)).toBe(false);
    expect(editor.documentBlock("switch")).not.toBeNull();
    expect(editor.documentBlock("close")).not.toBeNull();
    const sent = submit.mock.calls[0];
    if (!sent) throw new Error("Missing repeat operation.");
    wait.resolve(await port.submit(...sent));
    expect(await applying).toEqual({ kind: "applied" });
    expect(editor.finishRepeat(basis)).toBe(true);
    expect(state(editor).page.scratchDirty).toBe(true);
    expect(await port.read(sent[0].session, requestFor(state(editor).page))).toMatchObject({ canUndo: true });
  } finally {
    port.end();
    await port.exited;
    await rm(library, { recursive: true });
  }
});

test.each(["saved", "saved after a lost response", "copied after clear"] as const)(
  "a repeat can settle when the same revision is %s without losing Close or clipboard protection",
  async (intervening) => {
    const library = await mkdtemp(join(tmpdir(), "too-loud-repeat-corroboration-"));
    const port = startManagedRust(library);
    const saving = intervening.startsWith("saved");
    let interleave = false;
    let copied: Page["clipboard"];
    const submit = vi.fn<SessionPort["submit"]>(async (intent, request) => {
      const answer = await port.submit(intent, request);
      if (!interleave) return answer;
      interleave = false;
      const { reply, page } = answer;
      if (reply.result !== "done") throw new Error("Missing accepted repeat edit.");
      if (saving) {
        expect(page.project?.dirty).toBe(true);
        expect(
          await port.project({
            action: "save",
            session: intent.session,
            revision: reply.revision,
            operation: operation(),
          }),
        ).toMatchObject({ kind: "saved", project: { id: page.project?.id, dirty: false } });
      } else {
        const head = page.score.measures[0];
        if (!head) throw new Error("Missing bar for the concurrent copy.");
        const at = { measure: head.measure, number: head.number };
        const result = await port.submit(
          {
            ...intent,
            expected: reply.revision,
            operation: operation(),
            action: { do: "bars", command: "copy", from: at, to: at },
          },
          request,
        );
        expect(result.reply).toMatchObject({ result: "done", revision: reply.revision, change: { kind: "unchanged" } });
        expect(result.page.lastOperation).toBe(intent.operation);
        expect(result.page.clipboard?.count).toBe(1);
        copied = result.page.clipboard;
      }
      if (intervening === "saved after a lost response") throw new Error("The accepted repeat reply was lost.");
      return answer;
    });
    const read = vi.fn(port.read);
    try {
      const editor = new Editor({ ...port, submit, read }, undefined, {
        activationOf: () => 1,
        opened: () => {},
        existing: async () => {},
      });
      await editor.open("guitar");
      await enterFret(editor, 4);
      await editor.bars("copy");
      await editor.perform({ do: "extendBeats", by: 1 });
      await editor.passage("copy");
      editor.clearRange();
      expect(await editor.saveDocument()).toBe(true);
      if (!saving) {
        const basis = draft(editor);
        expect(await editor.applyRepeat(basis, counted, placed)).toEqual({ kind: "applied" });
        expect(editor.finishRepeat(basis)).toBe(true);
      }
      const original = state(editor);
      const basis = draft(editor);
      interleave = true;
      read.mockClear();
      submit.mockClear();
      expect(await editor.applyRepeat(basis, saving ? counted : "off", placed)).toEqual({ kind: "applied" });
      const attempts = intervening === "saved after a lost response" ? 2 : 1;
      expect(submit).toHaveBeenCalledTimes(attempts);
      expect(read).toHaveBeenCalledTimes(attempts);
      const first = submit.mock.calls[0];
      for (const [intent, request] of submit.mock.calls) {
        expect(intent).toBe(first?.[0]);
        expect(request).toBe(first?.[1]);
      }
      expect(editor.finishRepeat(basis)).toBe(true);
      expect(editor.hasPassageClipboard()).toBe(true);
      expect(state(editor).selected).toBe(original.selected);
      if (saving) {
        expect(state(editor).page.project?.dirty).toBe(true);
        expect(state(editor).page.clipboard).toEqual(original.page.clipboard);
        expect(await editor.saveDocument()).toBe(true);
        expect(state(editor).page.project?.dirty).toBe(false);
      } else {
        expect(state(editor).page.project?.dirty).toBe(false);
        expect(state(editor).page.clipboard).toEqual(copied);
        await editor.perform({ do: "goto", bar: 2 });
        expect(editor.canPassage("paste")).toBe(true);
        await editor.passage("paste");
        expect(currentCell(state(editor))).toMatchObject({ kind: "notes", notes: [{ stop: { fret: 4 } }] });
        expect(state(editor).page.clipboard).toEqual(copied);
      }
    } finally {
      port.end();
      await port.exited;
      await rm(library, { recursive: true });
    }
  },
);

test("Restore rejects a contradictory group on an unchanged managed revision and checks the same receipt", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-repeat-restore-"));
  const port = startManagedRust(library);
  const project = vi.fn<typeof port.project>(async (call) => {
    const answer = await port.project(call);
    if (answer.kind !== "restored" || !contradict) return answer;
    const { page } = answer;
    return { ...answer, page: { ...page, score: { ...page.score, repeatSections: [{ ...counted, times: 4 }] } } };
  });
  let contradict = true;
  try {
    const editor = new Editor({ ...port, project }, undefined, {
      activationOf: () => 1,
      opened: () => {},
      existing: async () => {},
    });
    await editor.open("guitar");
    const basis = draft(editor);
    expect(await editor.applyRepeat(basis, counted, placed)).toEqual({ kind: "applied" });
    expect(editor.finishRepeat(basis)).toBe(true);
    expect(await editor.saveDocument()).toBe(true);
    const original = state(editor);
    const scope = editor.savedVersionScope();
    if (!scope) throw new Error("Missing Restore scope.");
    const history = editor.savedVersions(scope, placed);
    await history?.refresh();
    const head = history?.state().page?.head;
    if (!head) throw new Error("Missing marked Save.");
    history.select("before", head);
    const selection = history.restoreSelection();
    if (!selection) throw new Error("Missing Restore selection.");
    project.mockClear();
    await editor.restoreSavedVersion(scope, selection, placed);
    await editor.idle();
    expect(editor.project().status).toBe("retryRestore");
    expect(state(editor).page).toBe(original.page);
    contradict = false;
    expect(await editor.checkRestoreResult()).toBe(true);
    await editor.idle();
    expect(project).toHaveBeenCalledTimes(2);
    expect(project.mock.calls[0]?.[0]).toBe(project.mock.calls[1]?.[0]);
    expect(editor.project().notice?.text).toBe("The working score already matched Save 1.");
    expect(state(editor).page).toBe(original.page);
  } finally {
    port.end();
    await port.exited;
    await rm(library, { recursive: true });
  }
});

test("Restore can show a canonical repeat and a safe transition offer when writing repeat sections is unavailable", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-read-only-repeat-form-"));
  const port = startManagedRust(library);
  let forgeForm = true;
  const project = vi.fn<typeof port.project>(async (call) => {
    const result = await port.project(call);
    if (result.kind !== "restored") return result;
    const { page } = result;
    // The Rust mixed-instrument fixture covers this capability separation at its source.
    const { repeatEditing: _editing, ...score } = page.score;
    if (!forgeForm) return { ...result, page: { ...page, score } };
    const { repeatSections: _sections, ...missingGroups } = score;
    return { ...result, page: { ...page, score: missingGroups } };
  });
  try {
    const editor = new Editor({ ...port, project }, undefined, {
      activationOf: () => 1,
      opened: () => {},
      existing: async () => {},
    });
    await editor.open("guitar");
    await enterFret(editor, 2);
    await editor.perform({ do: "time", by: 1 });
    await enterFret(editor, 4);
    await editor.perform({ do: "goto", bar: 1 });
    expect(transitionSelection(state(editor))).not.toBeNull();
    const basis = draft(editor);
    expect(await editor.applyRepeat(basis, counted, placed)).toEqual({ kind: "applied" });
    expect(editor.finishRepeat(basis)).toBe(true);
    expect(await editor.saveDocument()).toBe(true);
    await editor.perform({ do: "undo" });
    const linear = state(editor);
    expect(linear.page.score.nonlinearForm).toBeUndefined();

    const scope = editor.savedVersionScope();
    if (!scope) throw new Error("Missing Restore scope.");
    const history = editor.savedVersions(scope, placed);
    await history?.refresh();
    const head = history?.state().page?.head;
    if (!head) throw new Error("Missing repeat Save.");
    history.select("before", head);
    const selection = history.restoreSelection();
    if (!selection) throw new Error("Missing Restore selection.");
    project.mockClear();
    await editor.restoreSavedVersion(scope, selection, placed);
    await editor.idle();
    expect(editor.project().status).toBe("retryRestore");
    expect(state(editor).page).toBe(linear.page);
    forgeForm = false;
    expect(await editor.checkRestoreResult()).toBe(true);
    await editor.idle();
    expect(project).toHaveBeenCalledTimes(2);
    expect(project.mock.calls[0]?.[0]).toBe(project.mock.calls[1]?.[0]);
    expect(state(editor).page.score).toMatchObject({ nonlinearForm: "repeat", repeatSections: [counted] });
    expect(state(editor).page.score.repeatEditing).toBeUndefined();
    expect(editor.repeatAvailable()).toBe(false);
    expect(editor.structureAvailable()).toBe(false);
    expect(editor.sectionAvailable()).toBe(true);
    expect(transitionSelection(state(editor))).not.toBeNull();
  } finally {
    port.end();
    await port.exited;
    await rm(library, { recursive: true });
  }
});

test("Apply cannot install an unrelated nonlinear form using the original repeat receipt", async () => {
  const port = rustPort();
  let forgeForm = true;
  const forge = (page: Page): Page => {
    if (!forgeForm) return page;
    const { repeatSections: _sections, repeatEditing: _editing, ...score } = page.score;
    return { ...page, score: { ...score, nonlinearForm: "other" } };
  };
  const submit = vi.fn<SessionPort["submit"]>(async (...args) => {
    const result = await port.submit(...args);
    return { ...result, page: forge(result.page) };
  });
  const editor = new Editor({ ...port, submit, read: async (...args) => forge(await port.read(...args)) });
  await editor.open("guitar");
  const original = state(editor);
  const basis = draft(editor);
  expect(await editor.applyRepeat(basis, counted, placed)).toMatchObject({ kind: "uncertain" });
  expect(state(editor).page).toBe(original.page);
  expect(editor.finishRepeat(basis)).toBe(false);
  forgeForm = false;
  expect(await editor.checkRepeat(basis)).toEqual({ kind: "applied" });
  const sent = submit.mock.calls[0];
  for (const [intent, page] of submit.mock.calls) {
    expect(intent).toBe(sent?.[0]);
    expect(page).toBe(sent?.[1]);
  }
  expect(state(editor).page.score).toMatchObject({ nonlinearForm: "repeat", repeatSections: [counted] });
  expect(editor.finishRepeat(basis)).toBe(true);
});

async function writeFirstEndingTones(editor: Editor): Promise<void> {
  await editor.open("guitar");
  for (let quarter = 0; quarter < 3; quarter += 1) await editor.perform({ do: "time", by: 1 });
  await enterFret(editor, 2);
  expect(currentStop(state(editor))).toMatchObject({ number: 1, onset: "3" });
  await editor.perform({ do: "goto", bar: 2 });
  await enterFret(editor, 4);
  expect(currentStop(state(editor))).toMatchObject({ number: 2, onset: "0" });
  await editor.perform({ do: "goto", bar: 1 });
}

/** A well-formed same-string offer in written order, missing from the actual repeated project. */
function forgeFirstEndingOffer(page: Page): Page {
  const { score } = page;
  const staff = score.parts.flatMap(({ staves }) => staves).find((staff) => staff.staff === page.staff);
  const head = score.measures.find(({ number }) => number === 1);
  const first = staff?.bars.find(({ measure }) => measure === head?.measure);
  const secondHead = score.measures.find(({ number }) => number === 2);
  const second = staff?.bars.find(({ measure }) => measure === secondHead?.measure);
  const source = first?.voices.find(({ voice }) => voice === page.voice)?.cells.at(-1);
  const destination = second?.voices.find(({ voice }) => voice === page.voice)?.cells[0];
  if (source?.kind !== "notes" || destination?.kind !== "notes" || !destination.notes[0])
    throw new Error("Missing the written notes on the two sides of the first ending.");
  const offer = { note: destination.notes[0].note, ascending: true } as const;
  return {
    ...page,
    score: {
      ...score,
      measures: score.measures.map((bar) => (bar === head ? { ...bar, actualLength: "4" } : bar)),
      parts: score.parts.map((part) => ({
        ...part,
        staves: part.staves.map((staff) => ({
          ...staff,
          bars: staff.bars.map((bar) =>
            bar !== first
              ? bar
              : {
                  ...bar,
                  voices: bar.voices.map(({ cells, ...voice }) => ({
                    ...voice,
                    cells: cells.map((cell) =>
                      cell !== source
                        ? cell
                        : { ...cell, notes: cell.notes.map((note) => ({ ...note, transitionCandidate: offer })) },
                    ),
                  })),
                },
          ),
        })),
      })),
    },
  };
}

test("passive Follow refuses a transition offer that crosses into the first ending", async () => {
  const port = rustPort();
  const editor = new Editor(port);
  await writeFirstEndingTones(editor);
  const basis = draft(editor);
  expect(await editor.applyRepeat(basis, alternate, placed)).toEqual({ kind: "applied" });
  expect(editor.finishRepeat(basis)).toBe(true);
  const original = state(editor);
  const { session } = original.page.score;
  const request = { ...requestFor(original.page), count: 2 };
  const source = await port.read(session, { ...request, first: 3, caret: { number: 3, onset: "first" } });
  const candidate = await port.read(session, { ...request, first: 1, caret: { number: 1, onset: "first" } });
  const forged = forgeFirstEndingOffer(candidate);
  const internalCrossing = { kind: "counted", start: 1, end: 3, times: 2 } as const;
  expect(validScoreTransitions({ ...forged.score, repeatSections: [internalCrossing] })).toBe(true);
  const read = vi.fn<SessionPort["read"]>().mockResolvedValueOnce(forged).mockImplementation(port.read);
  const follow = new PlaybackFollow({ read }, 2);
  const active = { page: source, step: request.step };
  try {
    follow.update(7, active, 1, []);
    await expect.poll(() => follow.snapshot()?.enabled).toBe(false);
    expect(follow.snapshot()).toMatchObject({ owner: 7, page: null });
    expect(read).toHaveBeenCalledTimes(1);
    expect(follow.setEnabled(true)).toBe(true);
    follow.update(7, active, 1, []);
    await expect.poll(() => follow.snapshot()?.page?.score?.repeatSections).toEqual([alternate]);
    expect(follow.snapshot()?.page?.score?.measures.map(({ number }) => number)).toEqual([1, 2]);
    expect(read).toHaveBeenCalledTimes(2);
    expect(state(editor)).toBe(original);
  } finally {
    follow.update(null, null, null, []);
  }
});

test("opening and ordinary navigation never install the contradictory first-ending offer", async () => {
  const port = rustPort();
  const writer = new Editor(port);
  await writeFirstEndingTones(writer);
  const basis = draft(writer);
  expect(await writer.applyRepeat(basis, alternate, placed)).toEqual({ kind: "applied" });
  expect(writer.finishRepeat(basis)).toBe(true);
  const full = state(writer).page;
  const request = requestFor(full);
  const tail = await port.read(full.score.session, {
    ...request,
    first: 3,
    count: 4,
    caret: { number: 3, onset: "first" },
  });
  const forged = forgeFirstEndingOffer(full);
  const open = vi.fn<SessionPort["open"]>().mockResolvedValueOnce(forged).mockResolvedValueOnce(tail);
  const read = vi
    .fn<SessionPort["read"]>()
    .mockImplementationOnce(async (...args) => forgeFirstEndingOffer(await port.read(...args)))
    .mockImplementation(port.read);
  const editor = new Editor({ ...port, open, read });
  await expect(editor.open("guitar")).rejects.toThrow("invalid repeat projection");
  expect(editor.state()).toBeNull();
  await editor.open("guitar");
  expect(currentStop(state(editor)).number).toBe(3);
  await editor.perform({ do: "goto", bar: 1 });
  expect(currentStop(state(editor)).number).toBe(3);
  expect(state(editor).page).toBe(tail);
  await editor.perform({ do: "goto", bar: 1 });
  expect(currentStop(state(editor)).number).toBe(1);
  expect(state(editor).page.score.repeatSections).toEqual([alternate]);
  expect(read).toHaveBeenCalledTimes(2);
});

test("checked Apply and the Restore projection require a repeat without the forged first-ending offer", async () => {
  const port = rustPort();
  let forge = false;
  const project = (page: Page) => (forge ? forgeFirstEndingOffer(page) : page);
  const submit = vi.fn<SessionPort["submit"]>(async (...args) => {
    const answer = await port.submit(...args);
    return { ...answer, page: project(answer.page) };
  });
  const editor = new Editor({ ...port, submit, read: async (...args) => project(await port.read(...args)) });
  await writeFirstEndingTones(editor);
  const original = state(editor);
  const basis = draft(editor);
  submit.mockClear();
  forge = true;
  expect(await editor.applyRepeat(basis, alternate, placed)).toMatchObject({ kind: "uncertain" });
  expect(state(editor).page).toBe(original.page);
  expect(editor.finishRepeat(basis)).toBe(false);
  forge = false;
  expect(await editor.checkRepeat(basis)).toEqual({ kind: "applied" });
  expect(editor.finishRepeat(basis)).toBe(true);
  const applied = state(editor).page;
  expect(applied.score.revision).toBe((BigInt(original.page.score.revision) + 1n).toString());
  expect(validProjectedPage(applied)).toBe(true);
  expect(validProjectedPage(forgeFirstEndingOffer(applied))).toBe(false);
  const sent = submit.mock.calls[0];
  for (const [intent, scope] of submit.mock.calls) {
    expect(intent).toBe(sent?.[0]);
    expect(scope).toBe(sent?.[1]);
  }
});
