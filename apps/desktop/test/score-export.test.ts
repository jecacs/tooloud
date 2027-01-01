import { afterEach, expect, test, vi } from "vitest";
import { type DocumentLifecycle, Editor } from "../src/editor/editor.ts";
import type { ScoreExportBasis } from "../src/editor/score-export.ts";
import type { PlaybackState } from "../src/playback/player.ts";
import {
  type Intent,
  type Page,
  type PageRequest,
  PROJECT_REPLY_MS,
  type SessionPort,
  type Submitted,
} from "../src/session/protocol.ts";
import {
  type ScoreExportCall,
  type ScoreExportIdentity,
  type ScoreExportResult,
  type ScoreExportReview,
  validScoreExportStem,
} from "../src/session/score-export.ts";
import { DocumentDesk } from "../src/workspace/DocumentDesk.ts";
import { startRust } from "./rust.ts";

const page: Page = {
  score: {
    session: "s1",
    revision: "0",
    measureCount: 1,
    measures: [{ measure: "bar", number: 1, meter: { beats: 4, unit: 4 } }],
    parts: [
      {
        part: "guitar",
        instrument: {
          kind: "fretted",
          highestFret: 24,
          capo: 0,
          strings: [{ string: 1, open: { step: "E", octave: 4, alteration: 0 }, midi: 64 }],
        },
        staves: [
          {
            staff: "staff",
            bars: [
              {
                measure: "bar",
                clef: "treble",
                writtenKey: 0,
                ladder: [],
                voices: [
                  {
                    voice: 1,
                    cellCount: 1,
                    hasGap: true,
                    cells: [{ kind: "space", onset: "0", value: { base: "whole", dots: 0, tuplet: null } }],
                  },
                ],
              },
            ],
          },
        ],
      },
    ],
  },
  staff: "staff",
  voice: 1,
  caret: 0,
  stops: [{ measure: "bar", number: 1, onset: "0", beat: "1", cell: 0, within: 0, event: null }],
  lastOperation: null,
  canUndo: false,
  canRedo: false,
};

test("a local export opens without sending an edit and rejects a path as a name", async () => {
  const submit = vi.fn();
  const scoreExport = vi.fn();
  const editor = new Editor({
    open: async () => page,
    read: async () => page,
    submit,
    scoreExport,
    scoreExportFolder: "previewExports",
  });
  await editor.open("guitar");
  const original = editor.state();
  const basis = editor.beginScoreExport();
  if (!basis) throw new Error("Export draft did not open.");
  await editor.reviewScoreExport(basis, "midi", "../Score");
  expect(scoreExport).not.toHaveBeenCalled();
  expect(submit).not.toHaveBeenCalled();
  expect(editor.state()).toBe(original);
});

afterEach(() => vi.useRealTimers());

const issue = {
  code: "articulationConverted",
  count: 1,
  message: "Articulation is represented through duration.",
  part: 1,
  bar: 1,
  voice: 1,
};

function identity({ session, revision, operation, format, stem }: ScoreExportCall): ScoreExportIdentity {
  return { session, revision, operation, format, stem };
}

function seal(fileName: string): ScoreExportReview {
  return {
    ticket: "1".repeat(32),
    folder: "previewExports",
    fileName,
    bytes: 42,
    sha256: "a".repeat(64),
    parts: 1,
    writtenBars: 1,
    performedBars: 1,
    issues: [issue],
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((settle) => {
    resolve = settle;
  });
  return { promise, resolve };
}

function begin(editor: Editor): ScoreExportBasis {
  const basis = editor.beginScoreExport();
  if (!basis) throw new Error("Export draft did not open.");
  return basis;
}

function fake(deliver: (call: ScoreExportCall) => unknown | Promise<unknown>, openPage: Page = page) {
  // The fake replaces the runtime transport; protocol claims are checked independently by the Editor.
  const scoreExport = vi.fn(async (call: ScoreExportCall) => (await deliver(call)) as ScoreExportResult);
  const submit = vi.fn();
  const project = vi.fn();
  const port = {
    open: async () => openPage,
    read: async () => openPage,
    submit,
    project,
    scoreExport,
    scoreExportFolder: "previewExports",
  } satisfies SessionPort;
  return { port, submit, project, scoreExport };
}

test.each([
  ["midi", "Élan", "Élan.mid"],
  ["musicXml", "First exercise", "First exercise.musicxml"],
] as const)(
  "review and one exact explicit approval for %s preserve the editor state",
  async (format, stem, fileName) => {
    const review = seal(fileName);
    const { port, project, submit, scoreExport } = fake((call) => ({
      ...identity(call),
      kind: call.action.do === "review" ? "ready" : "written",
      review,
    }));
    const editor = new Editor(port);
    await editor.open("guitar");
    const original = editor.state();
    const basis = begin(editor);
    expect(basis).toEqual({ session: "s1", revision: "0", folder: "previewExports" });
    expect(editor.documentSwitchBlock()).toMatch(/open score export/);
    expect(editor.documentCloseBlock()).toMatch(/open score export/);
    expect(editor.beginSongInformation()).toBeNull();
    expect(editor.beginScoreExport()).toBeNull();
    await editor.approveScoreExport(basis);
    expect(scoreExport).toHaveBeenCalledTimes(0);

    await editor.reviewScoreExport(basis, format, stem);
    expect(editor.scoreExport()).toMatchObject({ phase: "ready", review });
    expect(scoreExport).toHaveBeenCalledExactlyOnceWith({
      session: "s1",
      revision: "0",
      operation: expect.stringMatching(/^(?!0{32})[0-9a-f]{32}$/),
      format,
      stem,
      action: { do: "review" },
    });
    const first = scoreExport.mock.calls[0]?.[0];
    if (!first) throw new Error("Missing export review.");
    expect(await editor.saveDocument()).toBe(false);
    await editor.perform({ do: "undo" });
    expect(project).not.toHaveBeenCalled();
    expect(submit).not.toHaveBeenCalled();
    expect(editor.state()).toBe(original);

    await Promise.all([editor.approveScoreExport(basis), editor.approveScoreExport(basis)]);
    expect(editor.scoreExport()).toMatchObject({ phase: "complete", review });
    expect(scoreExport).toHaveBeenCalledTimes(2);
    expect(scoreExport.mock.calls[1]?.[0]).toEqual({ ...identity(first), action: { do: "write", review } });
    expect(editor.state()).toBe(original);
    expect(editor.finishScoreExport(basis)).toBe(true);
    expect(editor.documentCloseBlock()).toBeNull();
    expect(begin(editor)).not.toBe(basis);
    await editor.approveScoreExport(basis);
    expect(scoreExport).toHaveBeenCalledTimes(2);
  },
);

test.each([
  ["wrong session", { session: "elsewhere" }],
  ["numeric revision", { revision: 0 }],
  ["wrong operation", { operation: "5".repeat(32) }],
  ["wrong format", { format: "musicXml" }],
  ["wrong stem", { stem: "Other exercise" }],
  ["unexpected top-level field", { directory: "/outside" }],
  ["absent review", { review: null }],
])("a ready response with %s grants no approval", async (_name, fault) => {
  const { port, scoreExport } = fake((call) => ({
    ...identity(call),
    kind: "ready",
    review: seal("Study.mid"),
    ...fault,
  }));
  const editor = new Editor(port);
  await editor.open("guitar");
  const basis = begin(editor);
  await editor.reviewScoreExport(basis, "midi", "Study");
  expect(editor.scoreExport()).toMatchObject({ phase: "unresolved", unresolved: "review" });
  await editor.approveScoreExport(basis);
  expect(scoreExport).toHaveBeenCalledTimes(1);
});

test.each([
  ["alternate folder", { folder: "homeExports" }],
  ["filename with path", { fileName: "folder/Study.mid" }],
  ["wrong extension", { fileName: "Study.musicxml" }],
  ["zero byte count", { bytes: 0 }],
  ["noninteger byte count", { bytes: 2.5 }],
  ["large byte count", { bytes: 16 * 1024 * 1024 + 1 }],
  ["bad ticket", { ticket: "A".repeat(32) }],
  ["bad digest", { sha256: "a".repeat(63) }],
  ["surplus part", { parts: 2 }],
  ["surplus written bar", { writtenBars: 2 }],
  ["surplus linear visit", { performedBars: 2 }],
  ["foreign issue field", { issues: [{ ...issue, position: 1 }] }],
  ["duplicate issue", { issues: [issue, issue] }],
  ["oversize issue count", { issues: [{ ...issue, count: 4_294_967_296 }] }],
  ["zero issue count", { issues: [{ ...issue, count: 0 }] }],
  ["null location", { issues: [{ ...issue, voice: null }] }],
  ["other part", { issues: [{ ...issue, part: 2 }] }],
  ["other bar", { issues: [{ ...issue, bar: 2 }] }],
  ["missing voice", { issues: [{ ...issue, voice: 4 }] }],
  ["long message", { issues: [{ ...issue, message: "é".repeat(129) }] }],
  ["message with a newline", { issues: [{ ...issue, message: "Two\nLines" }] }],
])("a review with %s stays unconfirmed", async (_name, fault) => {
  const { port, scoreExport } = fake((call) => ({
    ...identity(call),
    kind: "ready",
    review: { ...seal("Study.mid"), ...fault },
  }));
  const editor = new Editor(port);
  await editor.open("guitar");
  const basis = begin(editor);
  await editor.reviewScoreExport(basis, "midi", "Study");
  expect(editor.scoreExport()).toMatchObject({ phase: "unresolved", unresolved: "review" });
  await editor.approveScoreExport(basis);
  expect(scoreExport).toHaveBeenCalledTimes(1);
});

test.each([
  { ticket: "2".repeat(32) },
  { sha256: "b".repeat(64) },
  { bytes: 43 },
  { issues: [{ ...issue, count: 2 }] },
])("a modified written receipt cannot settle the approval (%j)", async (fault) => {
  const review = seal("Study.mid");
  const deliveredReview = structuredClone(review);
  const { port, scoreExport } = fake((call) => ({
    ...identity(call),
    kind: call.action.do === "review" ? "ready" : "written",
    review:
      call.action.do === "review" ? deliveredReview : call.action.do === "write" ? { ...review, ...fault } : review,
  }));
  const editor = new Editor(port);
  await editor.open("guitar");
  const basis = begin(editor);
  await editor.reviewScoreExport(basis, "midi", "Study");
  // A mutable transport object cannot change the approved echo.
  Object.assign(deliveredReview, { fileName: "Changed.mid" });
  await editor.approveScoreExport(basis);
  expect(editor.scoreExport()).toMatchObject({ phase: "unresolved", unresolved: "write" });
  await editor.checkScoreExport(basis);
  expect(editor.scoreExport()).toMatchObject({ phase: "complete", review });
  expect(scoreExport.mock.calls.map(([call]) => call.action.do)).toEqual(["review", "write", "check"]);
  expect(scoreExport.mock.calls[1]?.[0].action).toEqual({ do: "write", review });
});

test("Cancel disarms a held review and a newer draft cannot be replaced by its reply", async () => {
  const held = deferred<ScoreExportResult>();
  const { port, scoreExport } = fake((call) => {
    if (call.action.do === "cancel") return { ...identity(call), kind: "cancelled" };
    return call.stem === "Old study"
      ? held.promise
      : { ...identity(call), kind: "ready", review: seal("New study.mid") };
  });
  const editor = new Editor(port);
  await editor.open("guitar");
  const old = begin(editor);
  const pending = editor.reviewScoreExport(old, "midi", "Old study");
  const sent = scoreExport.mock.calls[0]?.[0];
  if (!sent) throw new Error("Missing export review.");
  expect(editor.scoreExport()).toMatchObject({ phase: "reviewing" });
  await editor.cancelScoreExport(old);
  expect(scoreExport.mock.calls[1]?.[0]).toEqual({ ...identity(sent), action: { do: "cancel" } });
  expect(editor.scoreExport()).toBeNull();
  const next = begin(editor);
  await editor.reviewScoreExport(next, "midi", "New study");
  held.resolve({ ...identity(sent), kind: "ready", review: seal("Old study.mid") });
  await pending;
  expect(editor.scoreExport()).toMatchObject({ basis: next, phase: "ready", review: { fileName: "New study.mid" } });
  await editor.approveScoreExport(old);
  expect(scoreExport.mock.calls.map(([call]) => call.action.do)).toEqual(["review", "cancel", "review"]);
});

test("a write timeout and reordered ready check keep approval blocked until named resolution", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const held = deferred<ScoreExportResult>();
  const review = seal("Study.mid");
  const { port, scoreExport } = fake((call) => {
    if (call.action.do === "write") return held.promise;
    if (call.action.do === "cancel") return { ...identity(call), kind: "cancelled" };
    return { ...identity(call), kind: "ready", review };
  });
  const editor = new Editor(port);
  await editor.open("guitar");
  const basis = begin(editor);
  await editor.reviewScoreExport(basis, "midi", "Study");
  const waiting = editor.approveScoreExport(basis);
  const write = scoreExport.mock.calls[1]?.[0];
  if (!write) throw new Error("Missing export approval.");
  expect(editor.scoreExport()).toMatchObject({ phase: "writing" });
  await editor.cancelScoreExport(basis);
  expect(editor.finishScoreExport(basis)).toBe(false);
  expect(editor.documentCloseBlock()).toMatch(/open score export/);
  expect(scoreExport).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS);
  await waiting;
  await editor.checkScoreExport(basis);
  expect(editor.scoreExport()).toMatchObject({ phase: "unresolved", unresolved: "write" });
  await editor.approveScoreExport(basis);
  expect(scoreExport).toHaveBeenCalledTimes(3);
  await editor.resolveScoreExport(basis);
  expect(scoreExport.mock.calls[3]?.[0]).toEqual({ ...identity(write), action: { do: "cancel" } });
  const resolved = editor.scoreExport();
  expect(resolved).toMatchObject({ phase: "failure", message: expect.stringMatching(/cancelled/) });
  const transport = scoreExport.mock.results[1]?.value;
  if (!transport) throw new Error("Missing the write transport promise.");
  const late = { ...identity(write), kind: "written", review } as const;
  held.resolve(late);
  await expect(transport).resolves.toEqual(late);
  await vi.advanceTimersByTimeAsync(0);
  expect(editor.scoreExport()).toBe(resolved);
  expect(editor.finishScoreExport(basis)).toBe(true);
  expect(editor.documentCloseBlock()).toBeNull();
});

test("an unresolved cancellation fences other tabs on the same connection until checked", async () => {
  let cancelAttempts = 0;
  const review = seal("Study.mid");
  const { port, scoreExport } = fake((call) => {
    if (call.action.do === "cancel") {
      cancelAttempts += 1;
      if (cancelAttempts === 1) throw new Error("Lost before reply");
      return { ...identity(call), kind: "cancelled" };
    }
    return { ...identity(call), kind: "ready", review };
  });
  const editor = new Editor(port);
  const other = new Editor(port);
  await editor.open("guitar");
  await other.open("guitar");
  const basis = begin(editor);
  await editor.reviewScoreExport(basis, "midi", "Study");
  await editor.cancelScoreExport(basis);
  expect(editor.scoreExport()).toMatchObject({ phase: "unresolved", unresolved: "cancel" });
  expect(other.beginScoreExport()).toBeNull();
  await editor.checkScoreExport(basis);
  expect(editor.scoreExport()).toMatchObject({ phase: "unresolved", unresolved: "cancel" });
  await editor.approveScoreExport(basis);
  await editor.resolveScoreExport(basis);
  expect(scoreExport.mock.calls.map(([call]) => call.action.do)).toEqual(["review", "cancel", "check", "cancel"]);
  expect(new Set(scoreExport.mock.calls.map(([call]) => call.operation)).size).toBe(1);
  expect(editor.scoreExport()).toBeNull();
  expect(other.beginScoreExport()).not.toBeNull();
});

test("an acknowledged leave restores Close after an unreachable approval without another write", async () => {
  const { port, scoreExport } = fake((call) => {
    if (call.action.do !== "review") throw new Error("Connection lost");
    return { ...identity(call), kind: "ready", review: seal("Study.mid") };
  });
  const editor = new Editor(port);
  await editor.open("guitar");
  const basis = begin(editor);
  await editor.reviewScoreExport(basis, "midi", "Study");
  await editor.approveScoreExport(basis);
  expect(editor.leaveScoreExport(basis)).toBe(false);
  await editor.checkScoreExport(basis);
  expect(editor.scoreExport()).toMatchObject({ phase: "unresolved", canLeave: true });
  expect(editor.leaveScoreExport(basis)).toBe(true);
  expect(editor.documentCloseBlock()).toBeNull();
  expect(editor.beginScoreExport()).toBeNull();
  expect(editor.scoreExportBlock()).toMatch(/Start a new app session/);
  expect(scoreExport.mock.calls.map(([call]) => call.action.do)).toEqual(["review", "write", "check"]);
});

test.each([
  ["adoption", null, { id: "1", dirty: false }],
  ["dirty to clean", { id: "1", dirty: true }, { id: "1", dirty: false }],
] as const)("a same-revision %s invalidates the approval", async (_name, before, after) => {
  const source = { ...page, project: before as Exclude<Page["project"], undefined> };
  const { port, scoreExport } = fake(
    (call) =>
      call.action.do === "review"
        ? { ...identity(call), kind: "ready", review: seal("Study.mid") }
        : { ...identity(call), kind: "cancelled" },
    source,
  );
  const editor = new Editor(port);
  await editor.open("guitar");
  const basis = begin(editor);
  await editor.reviewScoreExport(basis, "midi", "Study");
  expect(editor.scoreExport()?.phase).toBe("ready");
  source.project = after;
  await editor.approveScoreExport(basis);
  expect(scoreExport.mock.calls.map(([call]) => call.action.do)).toEqual(["review", "cancel"]);
  expect(editor.scoreExport()).toBeNull();
});

test("a late review loses a forced tab activation even when the score and revision are unchanged", async () => {
  const held = deferred<ScoreExportResult>();
  let activation = 1;
  const lifecycle: DocumentLifecycle = { activationOf: () => activation, opened: vi.fn(), existing: vi.fn() };
  const tabbed = { ...page, tabbed: true, scratchDirty: false } as const;
  const { port, scoreExport } = fake(
    (call) =>
      call.action.do === "review"
        ? held.promise
        : {
            ...identity(call),
            kind: "cancelled",
          },
    tabbed,
  );
  const editor = new Editor(port, undefined, lifecycle);
  await editor.open("guitar");
  const basis = begin(editor);
  const pending = editor.reviewScoreExport(basis, "midi", "Study");
  const sent = scoreExport.mock.calls[0]?.[0];
  if (!sent) throw new Error("Missing export review.");
  activation += 1;
  held.resolve({ ...identity(sent), kind: "ready", review: seal("Study.mid") });
  await pending;
  await editor.approveScoreExport(basis);
  expect(editor.scoreExport()).toBeNull();
  expect(scoreExport.mock.calls.map(([call]) => call.action.do)).toEqual(["review", "cancel"]);
});

test("Stop releases preview ownership without editing the score or resuming an old export action", async () => {
  const { port, scoreExport } = fake((call) => ({ ...identity(call), kind: "cancelled" }));
  const playback: PlaybackState = { phase: "starting", bar: null, progress: 0, message: null };
  const dispose = vi.fn();
  const editor = new Editor({ ...port, preview: vi.fn() }, (_prepare, changed) => ({
    async play() {
      changed(playback);
    },
    dispose,
  }));
  await editor.open("guitar");
  await editor.play();
  expect(editor.beginScoreExport()).toBeNull();
  expect(editor.scoreExportBlock()).toMatch(/Stop MIDI preview/);
  editor.stopPlayback();
  expect(dispose).toHaveBeenCalledOnce();
  const basis = begin(editor);
  await editor.approveScoreExport(basis);
  expect(scoreExport).not.toHaveBeenCalled();
  expect(editor.playback().phase).toBe("idle");
});

test("only plain Unicode stems within the UTF-8 limit pass", () => {
  for (const name of ["Élan_1", "鋼 1", "a".repeat(80), "é".repeat(40)]) expect(validScoreExportStem(name)).toBe(true);
  for (const name of [
    "",
    " score",
    "score_",
    "score.mid",
    "..",
    "a/b",
    "a\\b",
    "a\tb",
    "a\n",
    "a\u0000b",
    "a b",
    "a🪕b",
    "a".repeat(81),
    "é".repeat(41),
  ])
    expect(validScoreExportStem(name)).toBe(false);
});

test("fret input blocks the draft until the musician clears it", async () => {
  const { port, submit, scoreExport } = fake((call) => ({ ...identity(call), kind: "cancelled" }));
  const editor = new Editor(port);
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 1 });
  expect(editor.state()?.typed).toBe("1");
  expect(editor.scoreExportBlock()).toMatch(/finish the fret/);
  expect(editor.beginScoreExport()).toBeNull();
  expect(editor.state()?.typed).toBe("1");
  expect(scoreExport).not.toHaveBeenCalled();
  expect(submit).not.toHaveBeenCalled();
  await editor.perform({ do: "cancel" });
  expect(begin(editor)).toBeTruthy();
});

test("a named resolution reports the written receipt when an earlier write already won", async () => {
  const review = seal("Study.mid");
  const { port, scoreExport } = fake((call) => {
    if (call.action.do === "write") throw new Error("Write succeeded; response dropped");
    return { ...identity(call), kind: call.action.do === "review" ? "ready" : "written", review };
  });
  const editor = new Editor(port);
  await editor.open("guitar");
  const basis = begin(editor);
  await editor.reviewScoreExport(basis, "midi", "Study");
  await editor.approveScoreExport(basis);
  expect(editor.scoreExport()).toMatchObject({ phase: "unresolved", unresolved: "write" });
  await editor.resolveScoreExport(basis);
  expect(editor.scoreExport()).toMatchObject({ phase: "complete", review });
  expect(scoreExport.mock.calls.map(([call]) => call.action.do)).toEqual(["review", "write", "cancel"]);
  expect(new Set(scoreExport.mock.calls.map(([call]) => call.operation)).size).toBe(1);
});

test("a valid blocked response shows every issue and never grants approval", async () => {
  const issues = [issue, { code: "unsupportedBend", count: 2, message: "Bends cannot be exported.", part: 1 }];
  const { port, scoreExport } = fake((call) => ({
    ...identity(call),
    kind: "blocked",
    message: "Some techniques stop this export.",
    issues,
  }));
  const editor = new Editor(port);
  await editor.open("guitar");
  const basis = begin(editor);
  await editor.reviewScoreExport(basis, "midi", "Study");
  expect(editor.scoreExport()).toMatchObject({ phase: "failure", issues });
  await editor.approveScoreExport(basis);
  expect(scoreExport).toHaveBeenCalledTimes(1);
  expect(editor.finishScoreExport(basis)).toBe(true);
});

test("a checked unknown receipt after Host loss stays unresolved and releases only through acknowledged leave", async () => {
  const { port, scoreExport } = fake((call) => {
    if (call.action.do === "write") throw new Error("Host disconnected");
    if (call.action.do === "review") return { ...identity(call), kind: "ready", review: seal("Study.mid") };
    return { ...identity(call), kind: "unknown", message: "The earlier result is unknown." };
  });
  const editor = new Editor(port);
  await editor.open("guitar");
  const basis = begin(editor);
  await editor.reviewScoreExport(basis, "midi", "Study");
  await editor.approveScoreExport(basis);
  await editor.checkScoreExport(basis);
  expect(editor.scoreExport()).toMatchObject({
    phase: "unresolved",
    unresolved: "write",
    canLeave: true,
    message: expect.stringMatching(/destination manually/),
  });
  expect(editor.finishScoreExport(basis)).toBe(false);
  await editor.approveScoreExport(basis);
  expect(scoreExport.mock.calls.map(([call]) => call.action.do)).toEqual(["review", "write", "check"]);
  expect(editor.leaveScoreExport(basis)).toBe(true);
  expect(editor.documentSwitchBlock()).toBeNull();
});

test("Export availability follows another tab's held Copy and stops after unsubscribe", async () => {
  const rust = startRust();
  const hold = () => ({ received: deferred<Submitted>(), release: deferred<void>() });
  const held = [hold(), hold()];
  const submitted = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
    const transfer = held[submitted.mock.calls.length - 1];
    if (!transfer) throw new Error("Unexpected Copy request.");
    const answer = await rust.submit(intent, request);
    transfer.received.resolve(answer);
    await transfer.release.promise;
    return { ...answer, page: tabbed(answer.page) };
  });
  const scoreExport = vi.fn();
  const tabbed = (source: Page): Page => ({ ...source, tabbed: true, scratchDirty: false });
  const desk = new DocumentDesk({
    open: async (choice, request) =>
      choice === "guitarDuo"
        ? tabbed(await rust.open(choice, request))
        : tabbed({ ...page, score: { ...page.score, session: "s2" } }),
    read: async (session, request) => tabbed(await rust.read(session, request)),
    submit: submitted,
    scoreExport,
    scoreExportFolder: "previewExports",
  });
  const updates = vi.fn();
  let copy: Promise<void> | undefined;
  let unsubscribe: (() => void) | undefined;
  try {
    await desk.open("guitarDuo");
    const source = desk.state().active;
    await desk.open("guitar");
    const target = desk.state().active;
    if (!source || !target || source === target) throw new Error("Expected two different tabs.");
    expect(source.editor.beginScoreExport()).toBeNull();
    expect(target.editor.scoreExportBlock()).toBeNull();
    const original = target.editor.state();
    const originalSource = source.editor.state()?.page;

    for (const [index, transfer] of held.entries()) {
      expect(desk.select(source.id)).toBe(true);
      expect(source.editor.canPassage("copy")).toBe(true);
      copy = source.editor.passage("copy");
      const reply = await transfer.received.promise;
      expect(reply.reply).toMatchObject({ result: "done", change: { kind: "unchanged" } });
      expect(desk.select(target.id)).toBe(true);
      if (index === 0)
        unsubscribe = target.editor.subscribeScoreExport(() => updates(target.editor.scoreExportBlock()));
      expect(target.editor.scoreExportBlock()).toMatch(/Finish the current editor action/);
      expect(target.editor.beginScoreExport()).toBeNull();

      transfer.release.resolve();
      await copy;
      expect(source.editor.state()?.barNotice).toBe("Copied 1 beat.");
      expect(target.editor.hasPassageClipboard()).toBe(true);
      expect(target.editor.scoreExportBlock()).toBeNull();
      if (index === 0) {
        expect(updates).toHaveBeenCalledExactlyOnceWith(null);
        unsubscribe?.();
        unsubscribe = undefined;
        updates.mockClear();
      }
      const basis = begin(target.editor);
      expect(desk.select(source.id)).toBe(false);
      await target.editor.cancelScoreExport(basis);
      expect(updates).not.toHaveBeenCalled();
    }
    expect(target.editor.state()).toBe(original);
    expect(source.editor.state()?.page).toBe(originalSource);
    expect(scoreExport).not.toHaveBeenCalled();
    expect(submitted).toHaveBeenCalledTimes(2);
    for (const [intent] of submitted.mock.calls)
      expect(intent.action).toMatchObject({ do: "beats", passage: { command: "copy" } });
  } finally {
    unsubscribe?.();
    for (const transfer of held) transfer.release.resolve();
    await copy?.catch(() => undefined);
    rust.end();
  }
});
