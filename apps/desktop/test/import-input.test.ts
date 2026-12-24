import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Editor, ImportReplyLost } from "../src/editor/editor.ts";
import { uploadScore } from "../src/session/import.ts";
import type { ImportAccepted, ImportPort, PageRequest } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

function defer<T>(): { promise: Promise<T>; resolve: (value: T) => void } {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((settle) => {
    resolve = settle;
  });
  return { promise, resolve };
}

test("the file reader sends at most 64 KiB with only one chunk awaiting acknowledgement", async () => {
  const bytes = Uint8Array.from({ length: 65537 }, (_, i) => i % 251);
  const file = new File([bytes], "source.musicxml");
  const slice = vi.spyOn(file, "slice");
  const first = defer<void>();
  const acknowledged = defer<void>();
  const chunk = vi.fn(async (_token: string, offset: number, _data: string) => {
    if (offset === 0) {
      first.resolve();
      await acknowledged.promise;
    }
  });
  const reading = uploadScore(file, "original", { chunk }, new AbortController().signal);
  await first.promise;
  try {
    expect(slice.mock.calls).toEqual([[0, 65536]]);
    expect(chunk).toHaveBeenCalledTimes(1);
  } finally {
    acknowledged.resolve();
  }
  await reading;
  expect(slice.mock.calls).toEqual([
    [0, 65536],
    [65536, 65537],
  ]);
  expect(chunk.mock.calls).toEqual([
    ["original", 0, Buffer.from(bytes.subarray(0, 65536)).toString("base64")],
    ["original", 65536, Buffer.from(bytes.subarray(65536)).toString("base64")],
  ]);
});

test("cancelling while a file slice is read prevents that slice from reaching Rust", async () => {
  const file = new File(["fixture"], "source.musicxml");
  const slice = file.slice();
  const bytes = defer<ArrayBuffer>();
  vi.spyOn(file, "slice").mockReturnValue(slice);
  vi.spyOn(slice, "arrayBuffer").mockReturnValue(bytes.promise);
  const controller = new AbortController();
  const chunk = vi.fn();
  const reading = uploadScore(file, "cancelled", { chunk }, controller.signal);
  controller.abort();
  bytes.resolve(new ArrayBuffer(file.size));
  await expect(reading).rejects.toMatchObject({ name: "AbortError" });
  expect(chunk).not.toHaveBeenCalled();
});

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

const pageRequest: PageRequest = {
  first: 1,
  count: 16,
  step: { base: "quarter", dots: 0, tuplet: null },
  staff: null,
  voice: 1,
  caret: null,
};

function importPort(accept: ImportPort["accept"] = vi.fn()): ImportPort {
  return {
    start: vi.fn(async () => ({ token: "upload" })),
    chunk: vi.fn(),
    finish: vi.fn(),
    status: vi.fn(),
    cancel: vi.fn(),
    accept,
  };
}

test("start and accept refuse a waiting fret digit or a pending fingering choice", async () => {
  const imports = importPort();
  const editor = new Editor({ ...rust, imports });
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 2 });
  const digit = editor.state();
  expect(digit?.typed).toBe("2");
  expect(() => editor.startImport("source.musicxml", 42)).toThrow(/current input/);
  await expect(editor.acceptImport("upload")).rejects.toThrow(/current input/);
  expect(editor.state()).toBe(digit);

  await editor.perform({ do: "cancel" });
  await editor.perform({ do: "digit", digit: 0 });
  await editor.perform({ do: "view", view: "staff" });
  await editor.perform({ do: "letter", letter: "D" });
  const question = editor.state();
  expect(question?.problem?.kind).toBe("choose");
  expect(() => editor.startImport("source.musicxml", 42)).toThrow(/current input/);
  await expect(editor.acceptImport("upload")).rejects.toThrow(/current input/);
  expect(editor.state()).toBe(question);
  expect(imports.start).not.toHaveBeenCalled();
  expect(imports.accept).not.toHaveBeenCalled();
  await editor.perform({ do: "cancel" });
});

test("an edit that already left the queue still blocks an import decision", async () => {
  const imports = importPort();
  const sent = defer<void>();
  const finish = defer<void>();
  const editor = new Editor({
    ...rust,
    imports,
    submit: async (...call) => {
      sent.resolve();
      await finish.promise;
      return rust.submit(...call);
    },
  });
  await editor.open("guitar");
  const change = editor.perform({ do: "digit", digit: 0 });
  await sent.promise;
  try {
    expect(() => editor.startImport("source.musicxml", 42)).toThrow(/current input/);
    await expect(editor.acceptImport("upload")).rejects.toThrow(/current input/);
    expect(imports.start).not.toHaveBeenCalled();
    expect(imports.accept).not.toHaveBeenCalled();
  } finally {
    finish.resolve();
  }
  await change;
  expect(editor.state()?.page.canUndo).toBe(true);
});

test("held accept replies expire, and only the active retry can install the current page", async () => {
  const page = await rust.open("guitar", pageRequest);
  // The fake decision endpoint can commit independently of delivery of its reply.
  const accepted = await rust.open("guitar", pageRequest);
  const place = accepted.stops[0];
  if (!place) throw new Error("the new score has no start position");
  const { page: later } = await rust.submit(
    {
      session: accepted.score.session,
      expected: accepted.score.revision,
      operation: "f".repeat(32),
      action: {
        do: "edit",
        edits: [
          {
            do: "insertFret",
            at: { staff: accepted.staff, voice: 1, measure: place.measure, onset: place.onset },
            value: pageRequest.step,
            stop: { string: 1, fret: 0 },
          },
        ],
      },
    },
    pageRequest,
  );
  expect(later.score.revision).toBe("1");
  const delayed = defer<ImportAccepted>();
  const replyAfterDecision = defer<ImportAccepted>();
  const current = defer<ImportAccepted>();
  const accept = vi
    .fn<ImportPort["accept"]>()
    .mockReturnValueOnce(delayed.promise)
    .mockReturnValueOnce(replyAfterDecision.promise)
    .mockReturnValueOnce(new Promise<ImportAccepted>(() => {}))
    .mockReturnValueOnce(current.promise);
  const open = vi.fn(async () => page);
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, open, submit, imports: importPort(accept) });
  await editor.open("guitar");
  const earlier = editor.state();

  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const outcome = editor.acceptImport("score-to-open").catch((error: unknown) => error);
    expect(accept).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(1);
    await vi.runAllTimersAsync();
    expect(await outcome).toBeInstanceOf(ImportReplyLost);
    expect(vi.getTimerCount()).toBe(0);
    expect(accept).toHaveBeenCalledTimes(3);
    expect(editor.state()).toBe(earlier);
    await editor.perform({ do: "digit", digit: 0 });
    await expect(editor.open("piano")).rejects.toBeInstanceOf(ImportReplyLost);
    await expect(editor.acceptImport("another-score")).rejects.toThrow(/already in progress/);
    expect(submit).not.toHaveBeenCalled();
    expect(open).toHaveBeenCalledTimes(1);

    const attempt = accept.mock.calls[0];
    if (!attempt) throw new Error("the editor did not send an acceptance");
    const [token, operation] = attempt;
    expect(operation).toMatch(/^[a-f0-9]{32}$/);
    const receipt = { token, operation, session: accepted.score.session };
    const retry = editor.acceptImport(token);
    delayed.resolve({ receipt, page: accepted });
    await vi.advanceTimersByTimeAsync(0);
    expect(editor.state()).toBe(earlier);

    current.resolve({ receipt, page: later });
    await expect(retry).resolves.toEqual({ receipt, page: later });
    expect(vi.getTimerCount()).toBe(0);
    expect(accept.mock.calls).toEqual(Array.from({ length: 4 }, () => attempt));
    const installed = editor.state();
    expect(installed).toMatchObject({ score: "imported", page: later });
    replyAfterDecision.resolve({ receipt, page: accepted });
    await vi.advanceTimersByTimeAsync(0);
    expect(editor.state()).toBe(installed);
  } finally {
    vi.useRealTimers();
  }
});
