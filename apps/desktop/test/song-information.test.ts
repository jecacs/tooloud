import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { currentStop, Editor, type SongInformationDraft } from "../src/editor/editor.ts";
import type { PlaybackState } from "../src/playback/player.ts";
import { CallError } from "../src/session/port.ts";
import type { Intent, PageRequest, SongMetadata, Submitted } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

const empty: SongMetadata = { title: "", artist: "", author: "" };
const mint: SongMetadata = { title: "Mint & <Fir>", artist: "Era Quill", author: "Noé Orr" };
const thaw: SongMetadata = { title: "Thaw", artist: "", author: "" };

function draft(editor: Editor): SongInformationDraft {
  const basis = editor.beginSongInformation();
  if (!basis) throw new Error("The song information draft did not open.");
  return basis;
}

function makeEditor(submit = rust.submit) {
  return new Editor({ open: rust.open, read: rust.read, submit });
}

function version(editor: Editor) {
  const state = editor.state();
  if (!state) throw new Error("The score did not open.");
  return state;
}

test("a stale draft retains its values and requires deliberate reload before another Apply", async () => {
  const sent: Intent[] = [];
  let appliedElsewhere = false;
  const editor = makeEditor(async (intent, page) => {
    sent.push(intent);
    if (!appliedElsewhere) {
      appliedElsewhere = true;
      const change = await rust.submit(
        {
          ...intent,
          operation: "00000000000000000000000000000001",
          action: { do: "edit", edits: [{ do: "setSongMetadata", ...thaw }] },
        },
        page,
      );
      expect(change.reply).toMatchObject({ result: "done", revision: "1" });
    }
    return rust.submit(intent, page);
  });
  await editor.open("guitar");
  const original = draft(editor);
  expect(original.values).toEqual(empty);
  expect(await editor.applySongInformation(original, mint)).toMatchObject({ kind: "conflict" });
  expect(version(editor).page).toMatchObject({ songMetadata: thaw, score: { revision: "1" }, canUndo: true });
  expect(sent).toHaveLength(1);
  expect(await editor.applySongInformation(original, mint)).toMatchObject({ kind: "conflict" });
  expect(sent).toHaveLength(1);

  const reloaded = editor.reloadSongInformation(original);
  if (!reloaded) throw new Error("The current song information could not be reloaded.");
  expect(reloaded).toMatchObject({ values: thaw, revision: "1", session: original.session });
  expect(await editor.applySongInformation(reloaded, mint)).toEqual({ kind: "applied" });
  expect(sent).toHaveLength(2);
  expect(sent[1]?.operation).not.toBe(sent[0]?.operation);
  expect(sent[1]?.expected).toBe("1");
  expect(editor.finishSongInformation(reloaded)).toBe(true);
  await editor.perform({ do: "undo" });
  expect(version(editor).page.songMetadata).toEqual(thaw);
  const unchanged = draft(editor);
  const revision = version(editor).page.score.revision;
  expect(await editor.applySongInformation(unchanged, thaw)).toEqual({ kind: "applied" });
  expect(editor.finishSongInformation(unchanged)).toBe(true);
  expect(version(editor).page).toMatchObject({ score: { revision }, canRedo: true });
  await editor.perform({ do: "redo" });
  expect(version(editor).page.songMetadata).toEqual(mint);
});

test("retries after a lost response carry exactly the same edit and caret request", async () => {
  const sent: { intent: Intent; page: PageRequest }[] = [];
  let dead = true;
  const editor = makeEditor(async (intent, page): Promise<Submitted> => {
    sent.push({ intent, page });
    if (dead) throw new Error("No response from the session");
    return rust.submit(intent, page);
  });
  await editor.open("guitarDuo");
  const other = version(editor).page.score.parts[1]?.staves[0]?.staff;
  if (!other) throw new Error("The second guitar did not open.");
  expect(await editor.selectTrack(other, version(editor).page.score)).toBe(true);
  await editor.perform({ do: "time", by: 1 });
  const selected = version(editor);
  const revision = selected.page.score.revision;
  const position = currentStop(selected);
  expect(position.beat).toBe("2");
  const original = draft(editor);

  expect(await editor.applySongInformation(original, mint)).toMatchObject({ kind: "uncertain" });
  expect(editor.finishSongInformation(original)).toBe(false);
  expect(editor.reloadSongInformation(original)).toBeNull();
  expect(await editor.applySongInformation(original, thaw)).toMatchObject({ kind: "uncertain" });
  dead = false;
  expect(await editor.applySongInformation(original, thaw)).toEqual({ kind: "applied" });
  expect(sent).toHaveLength(4);
  expect(sent[0]).toMatchObject({
    intent: { expected: revision, action: { do: "edit", edits: [{ do: "setSongMetadata", ...mint }] } },
    page: { staff: other, caret: { measure: position.measure, onset: position.onset } },
  });
  expect(sent.every((entry) => entry.intent === sent[0]?.intent && entry.page === sent[0]?.page)).toBe(true);
  expect(editor.finishSongInformation(original)).toBe(true);
  expect(version(editor).page).toMatchObject({
    songMetadata: mint,
    score: { revision: String(BigInt(revision) + 1n) },
  });
  expect(currentStop(version(editor))).toEqual(position);
  expect(version(editor).selected).toEqual(selected.selected);
  await editor.perform({ do: "undo" });
  expect(version(editor).page.songMetadata).toEqual(empty);
  expect(currentStop(version(editor))).toEqual(position);
});

test("a read can recognize a committed write even when every submit answer was lost", async () => {
  const receipts: Submitted[] = [];
  const editor = makeEditor(async (intent, page) => {
    receipts.push(await rust.submit(intent, page));
    throw new Error("The response was lost after Rust applied the action");
  });
  await editor.open("guitar");
  const original = draft(editor);
  expect(await editor.applySongInformation(original, mint)).toEqual({ kind: "applied" });
  expect(receipts).toHaveLength(2);
  expect(receipts[1]).toEqual(receipts[0]);
  expect(version(editor).page).toMatchObject({ songMetadata: mint, score: { revision: "1" } });
  expect(editor.finishSongInformation(original)).toBe(true);
});

test.each(["idle", "error", "manual Stop"] as const)("song information opens after preview reaches %s", async (end) => {
  const idle: PlaybackState = { phase: "idle", bar: null, progress: 0, message: null };
  let report: (state: PlaybackState) => void = () => {
    throw new Error("Missing preview owner");
  };
  const editor = new Editor(
    {
      ...rust,
      preview: async () => {
        throw new Error("This test uses no audio output");
      },
    },
    (_preview, changed) => {
      report = changed;
      return {
        async play() {
          changed({ ...idle, phase: "starting" });
        },
        dispose() {},
      };
    },
  );
  await editor.open("guitar");
  const availability: boolean[] = [];
  const unsubscribe = editor.subscribeSongInformationAvailability(() => {
    availability.push(editor.songInformationAvailable());
  });

  try {
    expect(editor.songInformationAvailable()).toBe(true);
    await editor.play();
    expect(editor.playback().phase).toBe("starting");
    expect(availability.at(-1)).toBe(false);
    expect(editor.beginSongInformation()).toBeNull();

    report({ ...idle, phase: "playing", bar: 1 });
    expect(availability.at(-1)).toBe(false);
    expect(editor.beginSongInformation()).toBeNull();

    if (end === "manual Stop") editor.stopPlayback();
    else report({ ...idle, phase: end, message: end === "error" ? "Preview interrupted" : null });
    expect(availability.at(-1)).toBe(true);
    expect(editor.finishSongInformation(draft(editor))).toBe(true);
  } finally {
    unsubscribe();
    editor.stopPlayback();
  }
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((accept, refuse) => {
    resolve = accept;
    reject = refuse;
  });
  return { promise, resolve, reject };
}

test.each([
  { name: "no-op", values: empty, kind: "applied" },
  { name: "refusal", values: { ...empty, title: " Untrimmed" }, kind: "refused" },
])("a late $name resolves on Check without another submit", async ({ values, kind }) => {
  const heldReply = () => ({ received: deferred<Submitted>(), deliver: deferred<Submitted>() });
  const first = heldReply();
  const second = heldReply();
  const waiting = [first, second];
  const submit = vi.fn(async (intent: Intent, page: PageRequest) => {
    const held = waiting.shift();
    const answer = await rust.submit(intent, page);
    if (!held) return answer;
    held.received.resolve(answer);
    return held.deliver.promise;
  });
  const editor = makeEditor(submit);
  await editor.open("guitar");
  const initialPage = version(editor).page;
  const original = draft(editor);

  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const applying = editor.applySongInformation(original, values);
    const firstAnswer = await first.received.promise;
    await vi.advanceTimersByTimeAsync(5001);
    const secondAnswer = await second.received.promise;
    await vi.advanceTimersByTimeAsync(5001);
    expect(await applying).toMatchObject({ kind: "uncertain" });
    expect(editor.finishSongInformation(original)).toBe(false);
    expect(submit).toHaveBeenCalledTimes(2);
    expect(submit.mock.calls[0]?.[0]).toBe(submit.mock.calls[1]?.[0]);
    expect(submit.mock.calls[0]?.[1]).toBe(submit.mock.calls[1]?.[1]);

    first.deliver.resolve(firstAnswer);
    await vi.advanceTimersByTimeAsync(0);
    expect(version(editor).page).toBe(initialPage);

    if (kind === "refused") {
      expect(firstAnswer.reply.result).toBe("refused");
      // A receipt that refuses the edit must wait for the other attempt to settle.
      expect(await editor.applySongInformation(original, values)).toMatchObject({ kind: "uncertain" });
      expect(editor.finishSongInformation(original)).toBe(false);
      second.deliver.resolve(secondAnswer);
      await vi.advanceTimersByTimeAsync(0);
    } else {
      expect(firstAnswer.reply).toMatchObject({ result: "done", change: { kind: "unchanged" } });
    }

    expect(await editor.applySongInformation(original, values)).toMatchObject({ kind });
    expect(submit).toHaveBeenCalledTimes(2);
    expect(version(editor).page).toBe(initialPage);
    expect(editor.finishSongInformation(original)).toBe(true);

    const next = draft(editor);
    if (kind === "applied") {
      second.deliver.reject(new CallError("projectUncertain", "The earlier write could not be confirmed."));
      await vi.advanceTimersByTimeAsync(0);
      expect(editor.project().status).toBe("ready");
    }
    expect(await editor.applySongInformation(next, mint)).toEqual({ kind: "applied" });
    expect(submit).toHaveBeenCalledTimes(3);
    expect(submit.mock.calls[2]?.[0].operation).not.toBe(submit.mock.calls[0]?.[0].operation);
    expect(version(editor).page.songMetadata).toEqual(mint);
    expect(editor.finishSongInformation(next)).toBe(true);
  } finally {
    vi.useRealTimers();
  }
});

test.each(["projectUncertain", "closedSession", "sessionUnavailable"] as const)(
  "a late %s takes precedence over a competing receipt on Check",
  async (reason) => {
    const first = deferred<Submitted>();
    const second = deferred<Submitted>();
    const waiting = [first, second];
    const submit = vi.fn((_intent: Intent, _page: PageRequest) => {
      const held = waiting.shift();
      return held?.promise ?? Promise.reject(new Error("Unexpected extra submit"));
    });
    const read = vi.fn(rust.read);
    const editor = new Editor({ open: rust.open, read, submit });
    await editor.open("guitar");
    const initialPage = version(editor).page;
    const original = draft(editor);
    const message = "A local write could not be confirmed.";

    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const applying = editor.applySongInformation(original, empty);
      await vi.advanceTimersByTimeAsync(10_001);
      expect(await applying).toMatchObject({ kind: "uncertain" });
      expect(await read.mock.results.at(-1)?.value).toMatchObject({
        score: { revision: initialPage.score.revision },
        songMetadata: empty,
      });
      expect(submit).toHaveBeenCalledTimes(2);
      const competing = submit.mock.calls[1]?.[0];
      if (!competing) throw new Error("Missing competing request.");
      expect(competing).toBe(submit.mock.calls[0]?.[0]);

      first.reject(new CallError(reason, message));
      second.resolve({
        reply: {
          result: "done",
          operation: competing.operation,
          revision: competing.expected,
          change: { kind: "unchanged" },
        },
        page: initialPage,
      });
      await vi.advanceTimersByTimeAsync(0);
      expect(editor.project().status).toBe("ready");
      expect(version(editor).page).toBe(initialPage);
      expect(editor.finishSongInformation(original)).toBe(false);

      expect(await editor.applySongInformation(original, empty)).toMatchObject({ kind: "blocked" });
      expect(submit).toHaveBeenCalledTimes(2);
      if (reason === "projectUncertain")
        expect(editor.project()).toMatchObject({ status: "uncertain", error: message });
      else expect(version(editor).barNotice).toContain("no longer available");
      expect(editor.finishSongInformation(original)).toBe(true);
      expect(editor.songInformationAvailable()).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  },
);
