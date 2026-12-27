import { randomUUID } from "node:crypto";
import { expect, test, vi } from "vitest";
import { type Click, currentCell, currentStop, Editor, type EditorState, openingPage } from "../src/editor/editor.ts";
import { CallError } from "../src/session/port.ts";
import type {
  BeatClipboard,
  Edit,
  ImportPort,
  Intent,
  Page,
  PageRequest,
  SessionPort,
  Submitted,
} from "../src/session/protocol.ts";
import { DocumentDesk } from "../src/workspace/DocumentDesk.ts";
import { startRust } from "./rust.ts";

function now(editor: Editor): EditorState {
  const state = editor.state();
  if (!state) throw new Error("Missing open score.");
  return state;
}

function endpoint({ measure, number, onset, event }: Page["stops"][number]) {
  if (!event) throw new Error("Expected a written event.");
  return { bar: { measure, number }, onset, event };
}

test("copies exactly two written beats without history and shares the checked token with another editor on the port", async () => {
  const source = startRust();
  const destination = startRust();
  try {
    let sourceState: EditorState;
    let destinationState: EditorState;
    let token: string;
    const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
      const origin = submit.mock.calls.length === 1 ? sourceState : destinationState;
      expect(intent.session).toBe(origin.page.score.session);
      expect(intent.expected).toBe(origin.page.score.revision);
      expect(request).toMatchObject({ staff: origin.page.staff, voice: origin.page.voice });
      if (origin === destinationState) {
        expect(intent.action).toEqual({
          do: "beats",
          passage: {
            command: "paste",
            at: {
              part: origin.page.score.parts[0]?.part,
              staff: origin.page.staff,
              voice: 1,
              bar: { measure: currentStop(origin).measure, number: 1 },
              onset: "0",
            },
            clipboard: token,
            replace: false,
          },
        });
        return {
          reply: {
            result: "refused",
            refusal: { reason: "testRefusal", message: "Paste scope checked.", choices: [] },
          },
          page: origin.page,
        };
      }
      const stop = currentStop(origin);
      const second = origin.page.stops[origin.caret + 1];
      if (!second) throw new Error("Missing second written event.");
      expect(intent.action).toEqual({
        do: "beats",
        passage: {
          command: "copy",
          range: {
            part: origin.page.score.parts[1]?.part,
            staff: origin.page.staff,
            voice: 1,
            from: { ...endpoint(stop), onset: "0" },
            to: { ...endpoint(second), onset: "1" },
          },
          previous: null,
        },
      });
      token = `${intent.session}:${intent.operation}`;
      const answer = {
        reply: {
          result: "done",
          change: { kind: "unchanged" },
          operation: intent.operation,
          revision: intent.expected,
        },
        page: origin.page,
        beatClipboard: { token, count: 2 },
      } as const;
      return answer;
    });
    const port: SessionPort = {
      open: (score, request) =>
        (score === "guitarDuo" ? source : destination)
          .open(score, request)
          .then((page) =>
            score === "guitarDuo" ? page : { ...page, score: { ...page.score, session: "destination" } },
          ),
      read: source.read,
      submit,
    };
    const first = new Editor(port);
    const next = new Editor(port);
    await first.open("guitarDuo");
    const { score } = now(first).page;
    const secondStaff = score.parts[1]?.staves[0]?.staff;
    if (!secondStaff) throw new Error("Missing second guitar.");
    expect(await first.selectTrack(secondStaff, score)).toBe(true);
    await first.perform({ do: "extendBeats", by: 1 });
    sourceState = now(first);
    await next.open("piano");
    destinationState = now(next);
    expect(sourceState.page.score.session).not.toBe(destinationState.page.score.session);

    await first.passage("copy");
    expect(submit).toHaveBeenCalledTimes(1);
    const after = now(first);
    expect(after.range).toBe(sourceState.range);
    expect(after.selected).toBe(sourceState.selected);
    expect(after.page).toMatchObject({
      score: { revision: sourceState.page.score.revision },
      lastOperation: sourceState.page.lastOperation,
      canUndo: sourceState.page.canUndo,
      canRedo: sourceState.page.canRedo,
    });
    await next.passage("paste");
    expect(submit).toHaveBeenCalledTimes(2);
    expect(now(next).barNotice).toBe("Paste scope checked.");
  } finally {
    source.end();
    destination.end();
  }
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((settled, failed) => {
    resolve = settled;
    reject = failed;
  });
  return { promise, resolve, reject };
}

function copied(intent: Intent, page: Page, count = 1): Submitted {
  return {
    reply: { result: "done", change: { kind: "unchanged" }, operation: intent.operation, revision: intent.expected },
    page,
    beatClipboard: { token: `${intent.session}:${intent.operation}`, count },
  };
}

function refused(page: Page, reason: string, beatClipboard: BeatClipboard | null = null): Submitted {
  return { reply: { result: "refused", refusal: { reason, message: reason, choices: [] } }, page, beatClipboard };
}

test.each([256, 257])(
  "keeps a %i-event selection after a real technique receipt in either direction",
  async (length) => {
    const rust = startRust();
    try {
      const request = {
        first: 1,
        count: 16,
        step: { base: "quarter", dots: 0, tuplet: null },
        staff: null,
        voice: 1,
        caret: null,
      } as const;
      let page = await rust.open("guitarDuo", request);
      const edits: Edit[] = Array.from({ length: 257 }, (_, index) => {
        const bar = page.score.measures[1 + Math.floor(index / 32)];
        const eighths = index % 32;
        const divisor = [8, 4, 2, 1].find((candidate) => eighths % candidate === 0) ?? 1;
        const onset = divisor === 8 ? String(eighths / 8) : `${eighths / divisor}/${8 / divisor}`;
        if (!bar) throw new Error("Missing dense passage bar.");
        const at = { measure: bar.measure, onset, staff: page.staff, voice: 1 };
        const value = { base: "thirtySecond", dots: 0, tuplet: null } as const;
        return index === 0
          ? { do: "insertFret", at, value, stop: { string: 1, fret: 3 } }
          : { do: "insertRest", at, value };
      });
      const write = async (edits: Edit[]) => {
        const operation = randomUUID().replaceAll("-", "");
        const changed = await rust.submit(
          { session: page.score.session, expected: page.score.revision, operation, action: { do: "edit", edits } },
          request,
        );
        expect(changed.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
        page = changed.page;
      };
      for (let first = 0; first < edits.length; first += 32) await write(edits.slice(first, first + 32));
      const chord = page.score.parts[0]?.staves[0]?.bars[1]?.voices[0]?.cells[0];
      if (chord?.kind !== "notes") throw new Error("Missing the opening attack.");
      await write([{ do: "addFret", event: chord.event, stop: { string: 2, fret: 7 } }]);
      const fullChord = page.score.parts[0]?.staves[0]?.bars[1]?.voices[0]?.cells[0];
      if (fullChord?.kind !== "notes" || !fullChord.notes[1]) throw new Error("Missing the second chord member.");
      const member = fullChord.notes[1].note;
      const submit = vi.fn(rust.submit);
      const editor = new Editor({ open: async () => page, read: rust.read, submit });
      await editor.open("guitarDuo");
      const choose = (number: number, onset: string, note: string | null): Click => {
        const { page: live } = now(editor);
        const stop = live.stops.find((stop) => stop.number === number && stop.onset === onset);
        if (!stop?.event) throw new Error("Expected an issued endpoint.");
        return {
          score: live.score,
          measure: stop.measure,
          onset: stop.onset,
          staff: live.staff,
          view: "tab",
          string: 2,
          place: null,
          inside: null,
          note,
        };
      };
      for (const reversed of [false, true]) {
        const left = choose(2, "0", member);
        const right = length === 256 ? choose(9, "31/8", null) : choose(10, "0", null);
        if (reversed) editor.selectBeats(right, left);
        else editor.selectBeats(left, right);
        const before = now(editor);
        expect(before.range).toMatchObject({ kind: "beats", anchor: { onset: reversed ? right.onset : "0" } });
        expect(before.selected).toBe(reversed ? null : member);
        expect(editor.canPassage("copy")).toBe(length === 256);
        expect(editor.canPassage("cut")).toBe(length === 256);
        expect(editor.canPassage("clear")).toBe(true);
        expect(editor.canPassage("setPalmMute")).toBe(true);
        await editor.passage("setPalmMute");
        expect(submit.mock.lastCall?.[0].action).toMatchObject({
          do: "beats",
          passage: {
            command: "technique",
            enabled: !reversed,
            range: { from: { bar: { number: 2 }, onset: "0" }, to: { bar: { number: length === 256 ? 9 : 10 } } },
          },
        });
        const after = now(editor);
        const revision = String(BigInt(before.page.score.revision) + 1n);
        expect(after.page.score.revision).toBe(revision);
        expect(after.range).toEqual({ ...before.range, revision });
        expect(after.selected).toBe(before.selected);
        expect(after.barNotice).toBeNull();
        expect(editor.documentCloseBlock()).toBeNull();
      }
      expect(submit).toHaveBeenCalledTimes(2);
    } finally {
      rust.end();
    }
  },
);

/** Real isolated session projections adapted to the tabbed lifetime of the checked test port. */
function tabbedScores() {
  const hosts = [startRust(), startRust()];
  type Host = (typeof hosts)[number];
  const tabs = new Map<string, { host: Host; session: string }>();
  function tabbed(page: Page, id: string): Page {
    return { ...page, tabbed: true, scratchDirty: false, score: { ...page.score, session: id } };
  }
  function tab(id: string) {
    const value = tabs.get(id);
    if (!value) throw new CallError("closedSession", "The score has closed.");
    return value;
  }
  const open: SessionPort["open"] = async (choice, request, operation) => {
    const host = hosts[tabs.size];
    if (!host || !operation) throw new Error("Expected a fresh tabbed Open.");
    const page = await host.open(choice, request);
    const id = `tab-${tabs.size + 1}`;
    tabs.set(id, { host, session: page.score.session });
    return tabbed(page, id);
  };
  const read: SessionPort["read"] = async (id, request) => {
    const { host, session } = tab(id);
    return tabbed(await host.read(session, request), id);
  };
  const submit: SessionPort["submit"] = async (intent, request) => {
    const { host, session } = tab(intent.session);
    const answer = await host.submit({ ...intent, session }, request);
    return { ...answer, page: tabbed(answer.page, intent.session) };
  };
  return {
    open,
    read,
    submit,
    end: () => {
      for (const host of hosts) host.end();
    },
  };
}

function active(desk: DocumentDesk): Editor {
  const editor = desk.state().active?.editor;
  if (!editor) throw new Error("Missing document tab.");
  return editor;
}

function confirmation(editor: Editor) {
  const decision = now(editor).barDecision;
  if (!decision) throw new Error("Missing Paste decision.");
  expect(decision.command).toBe("pasteBeats");
  return decision;
}

test("a delayed Copy can be parked, fences both pastes, and its checked late reply survives source Close", async () => {
  const rust = tabbedScores();
  try {
    const received = deferred<Submitted>();
    const release = deferred<Submitted>();
    const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
      if (intent.action.do !== "beats") return rust.submit(intent, request);
      if (intent.action.passage.command === "copy") {
        received.resolve(copied(intent, await rust.read(intent.session, request)));
        return release.promise;
      }
      return refused(await rust.read(intent.session, request), "pasteChecked");
    });
    const project = vi.fn<NonNullable<SessionPort["project"]>>(async (call) => ({
      kind: "closed",
      session: call.session,
    }));
    const port: SessionPort = { ...rust, submit, project };
    const desk = new DocumentDesk(port);
    await desk.open("guitarDuo");
    const source = active(desk);
    await desk.open("guitarDuo");
    const destination = active(desk);
    const sourceId = now(source).page.score.session;
    const destinationId = now(destination).page.score.session;
    await destination.bars("copy");
    submit.mockClear();
    expect(desk.select(sourceId)).toBe(true);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const copy = source.passage("copy");
    const answer = await received.promise;
    expect(source.documentCloseBlock()).toMatch(/unknown/);
    expect(desk.select(destinationId)).toBe(true);
    expect(destination.hasPassageClipboard()).toBe(true);
    expect(destination.canPassage("paste")).toBe(false);
    await destination.passage("paste");
    await destination.bars("paste");
    expect(submit).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(5001);
    await copy;
    expect(source.documentCloseBlock()).toMatch(/unknown/);
    release.resolve(answer);
    await vi.waitFor(() => expect(destination.canPassage("paste")).toBe(true));
    await desk.requestClose(sourceId);
    expect(project).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ action: "closeProject", session: sourceId }),
    );
    expect(desk.state().items.map(({ id }) => id)).toEqual([destinationId]);
    expect(new Editor({ ...port }).hasPassageClipboard()).toBe(false);
    await destination.passage("paste");
    expect(submit).toHaveBeenCalledTimes(2);
    expect(submit.mock.calls[1]?.[0]).toMatchObject({
      session: destinationId,
      action: { do: "beats", passage: { command: "paste", clipboard: answer.beatClipboard?.token } },
    });
  } finally {
    vi.useRealTimers();
    rust.end();
  }
});

test.each([
  { command: "copy", committed: true },
  { command: "cut", committed: true },
  { command: "clear", committed: false },
  { command: "paste", committed: false },
  { command: "setPalmMute", committed: true },
] as const)("unanswered $command protects the import origin (committed=$committed)", async ({ command, committed }) => {
  const rust = startRust();
  const discard = deferred<void>();
  const entered = deferred<void>();
  try {
    let armed = false;
    let accepted: Submitted | undefined;
    const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
      if (armed && submit.mock.calls.length === 1) {
        if (committed) accepted = await rust.submit(intent, request);
        entered.resolve();
        await discard.promise;
        throw new Error("The passage response did not arrive.");
      }
      return rust.submit(intent, request);
    });
    const start = vi.fn<ImportPort["start"]>(async ({ generation }) => ({ token: `reviewed-guitar-${generation}` }));
    const accept = vi.fn<ImportPort["accept"]>(async (token, operation) => {
      const page = await rust.open("guitar", openingPage());
      return { page, receipt: { token, operation, session: page.score.session } };
    });
    const unexpected = () => Promise.reject(new Error("Unexpected import staging call."));
    const editor = new Editor({
      ...rust,
      submit,
      imports: { start, accept, chunk: unexpected, finish: unexpected, status: unexpected, cancel: unexpected },
    });
    await editor.open("guitar");
    await editor.perform({ do: "digit", digit: 3 });
    await editor.perform({ do: "time", by: 1 });
    await editor.perform({ do: "digit", digit: 5 });
    await editor.perform({ do: "time", by: -1 });
    await editor.passage("copy");
    const seed = await submit.mock.results.at(-1)?.value;
    expect(seed?.beatClipboard?.count).toBe(1);
    const clipboard = seed?.beatClipboard?.token;
    if (!clipboard) throw new Error("Missing the existing beat clipboard.");
    if (command === "paste") {
      await editor.perform({ do: "time", by: 1 });
      await editor.perform({ do: "time", by: 1 });
      expect(currentCell(now(editor)).kind).toBe("space");
    } else {
      await editor.perform({ do: "extendBeats", by: 1 });
      expect(now(editor).range).toMatchObject({ kind: "beats", anchor: { onset: "0" }, focus: { onset: "1" } });
    }

    const name = "guitar.musicxml";
    const upload = () => editor.startImport(name, 100, new AbortController());
    const reviewed = upload();
    expect(reviewed.selection.generation).toBe("1");
    const { token } = await reviewed.reply;
    start.mockClear();
    const before = now(editor);
    const blocked = async () => {
      expect(() => upload()).toThrow(/current input before importing a score/);
      await expect(editor.acceptImport(token, name)).rejects.toThrow(/current input before importing a score/);
      expect(start).not.toHaveBeenCalled();
      expect(accept).not.toHaveBeenCalled();
      expect(now(editor).page).toBe(before.page);
      expect(now(editor).range).toBe(before.range);
      expect(editor.hasPassageClipboard()).toBe(true);
    };
    submit.mockClear();
    armed = true;
    const pending = editor.passage(command);
    await blocked();
    await entered.promise;
    await blocked();
    discard.resolve();
    await pending;
    expect(now(editor).barNotice).toMatch(/Press Enter/);
    await blocked();
    expect(submit).toHaveBeenCalledTimes(1);
    expect(editor.documentCloseBlock()).toMatch(/unknown/);

    const initialRequest = submit.mock.calls[0];
    if (!initialRequest) throw new Error("Missing the original passage request.");
    const passage = initialRequest[0].action;
    if (passage.do !== "beats") throw new Error("Missing the original passage intent.");
    if ("previous" in passage.passage) expect(passage.passage.previous).toBe(clipboard);
    if ("clipboard" in passage.passage) expect(passage.passage.clipboard).toBe(clipboard);
    await editor.perform({ do: "confirm" });
    expect(submit.mock.calls).toEqual([initialRequest, initialRequest]);
    const checked = await submit.mock.results[1]?.value;
    expect(checked?.reply).toMatchObject({
      result: "done",
      operation: initialRequest[0].operation,
      change: { kind: command === "copy" ? "unchanged" : "edited" },
    });
    if (committed) expect(checked?.reply).toEqual(accepted?.reply);
    const tokenAfter =
      command === "copy" || command === "cut"
        ? `${before.page.score.session}:${initialRequest[0].operation}`
        : clipboard;
    expect(checked?.beatClipboard?.token).toBe(tokenAfter);
    const restored = now(editor).page.score;
    expect(restored.session).toBe(before.page.score.session);
    expect(BigInt(restored.revision) - BigInt(before.page.score.revision)).toBe(command === "copy" ? 0n : 1n);
    expect(editor.documentCloseBlock()).toBeNull();
    if (command === "cut" || command === "clear") {
      expect(currentCell(now(editor)).kind).toBe("rest");
      await editor.perform({ do: "extendBeats", by: 1 });
      expect(now(editor).range?.kind).toBe("beats");
    }

    const next = upload();
    expect(next.selection).toEqual({ session: restored.session, revision: restored.revision, generation: "2" });
    const admitted = await next.reply;
    expect(admitted.token).not.toBe(token);
    expect(start).toHaveBeenCalledExactlyOnceWith({ ...next.selection, name, size: 100 }, expect.any(AbortSignal));
    const imported = await editor.acceptImport(admitted.token, name);
    expect(accept).toHaveBeenCalledExactlyOnceWith(admitted.token, expect.stringMatching(/^[0-9a-f]{32}$/u));
    expect(imported.receipt.session).not.toBe(restored.session);
    expect(now(editor).page.score.session).toBe(imported.receipt.session);
  } finally {
    discard.resolve();
    rust.end();
  }
});

test.each(["transport failure", "checked late receipt"])(
  "four pending requests fence Close and Copy recovers after a %s",
  async (settlement) => {
    const rust = tabbedScores();
    try {
      const held = Array.from({ length: 4 }, () => deferred<Submitted>());
      const sent = Array.from({ length: 4 }, () => deferred<void>());
      let pause = false;
      const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
        const index = submit.mock.calls.length - 1;
        const attempt = held[index];
        if (pause && attempt) {
          sent[index]?.resolve();
          return attempt.promise;
        }
        const page = await rust.read(intent.session, request);
        if (intent.action.do === "beats" && intent.action.passage.command === "paste") {
          return refused(page, "verifiedPaste");
        }
        return copied(intent, page);
      });
      const project = vi.fn<NonNullable<SessionPort["project"]>>(async (call) => ({
        kind: "closed",
        session: call.session,
      }));
      const desk = new DocumentDesk({ ...rust, submit, project });
      await desk.open("guitarDuo");
      const source = active(desk);
      const from = now(source).page;
      await desk.open("guitarDuo");
      const destination = active(desk);
      const to = now(destination).page;
      await destination.passage("copy");
      const old = submit.mock.lastCall?.[0];
      if (!old) throw new Error("Missing previously copied beat.");
      expect(destination.canPassage("paste")).toBe(true);
      expect(desk.select(from.score.session)).toBe(true);
      submit.mockClear();
      pause = true;
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
      for (const [index, entered] of sent.entries()) {
        const work = index === 0 ? source.passage("copy") : source.perform({ do: "confirm" });
        await entered.promise;
        expect(source.documentCloseBlock()).toMatch(/Waiting for the current request/);
        expect(now(source).barNotice ?? "").not.toMatch(/Press Enter/);
        await desk.requestClose(from.score.session);
        expect(now(source).barNotice).toMatch(/Waiting for the current request/);
        expect(desk.state().error).toBeNull();
        await vi.advanceTimersByTimeAsync(5001);
        await work;
      }
      const original = submit.mock.calls[0];
      if (!original) throw new Error("Missing held Copy envelope.");
      expect(original[0].action).toMatchObject({
        do: "beats",
        passage: { command: "copy", previous: `${old.session}:${old.operation}` },
      });
      expect(submit.mock.calls).toEqual(Array(4).fill(original));
      await source.perform({ do: "confirm" });
      const saturated = "Previous beat action requests are still pending. No further request was issued.";
      expect(now(source).barNotice).toBe(saturated);
      expect(source.documentCloseBlock()).toBe(saturated);
      expect(submit).toHaveBeenCalledTimes(4);
      expect(now(source).page).toBe(from);
      expect(now(destination).page).toBe(to);
      expect(destination.canPassage("paste")).toBe(false);
      await desk.requestClose(from.score.session);
      expect(project).not.toHaveBeenCalled();
      expect(desk.state().error).toBeNull();
      expect(desk.select(to.score.session)).toBe(true);
      await destination.passage("paste");
      expect(submit).toHaveBeenCalledTimes(4);

      const reply = copied(original[0], from);
      if (settlement === "transport failure") held[0]?.reject(new Error("The connection ended."));
      else held[0]?.resolve(reply);
      await vi.advanceTimersByTimeAsync(0);
      await source.idle();
      expect(desk.select(from.score.session)).toBe(true);
      if (settlement === "transport failure") {
        expect(now(source).barNotice).toMatch(/Press Enter to check the same action/);
        expect(desk.state().error).toBeNull();
        expect(source.documentCloseBlock()).toMatch(/unknown/);
        expect(destination.canPassage("paste")).toBe(false);
        await source.perform({ do: "confirm" });
        expect(submit.mock.calls).toEqual(Array(5).fill(original));
      } else {
        expect(submit.mock.calls).toEqual(Array(4).fill(original));
      }
      expect(now(source).barNotice).toBe("Copied 1 beat.");
      expect(now(source).page).toBe(from);
      expect(source.documentCloseBlock()).toBeNull();
      expect(desk.state().error).toBeNull();
      expect(destination.canPassage("paste")).toBe(true);

      await destination.passage("copy");
      const newer = submit.mock.lastCall?.[0];
      if (!newer) throw new Error("Missing newer clipboard token.");
      const currentToken = `${newer.session}:${newer.operation}`;
      expect(newer.action).toMatchObject({ passage: { command: "copy", previous: reply.beatClipboard?.token } });
      for (const duplicate of held.slice(1)) duplicate.resolve(reply);
      await vi.advanceTimersByTimeAsync(0);
      await source.idle();
      await destination.passage("paste");
      expect(submit.mock.lastCall?.[0].action).toMatchObject({
        passage: { command: "paste", clipboard: currentToken },
      });
    } finally {
      vi.useRealTimers();
      rust.end();
    }
  },
);

test("Paste decisions cannot move to another caret, survive a changed token or write after Escape", async () => {
  const rust = tabbedScores();
  try {
    let installed: BeatClipboard | null = null;
    const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
      const page = await rust.read(intent.session, request);
      if (intent.action.do !== "beats") throw new Error("Unexpected bar edit.");
      if (intent.action.passage.command === "copy") {
        const answer = copied(intent, page);
        installed = answer.beatClipboard ?? null;
        return answer;
      }
      expect(intent.action.passage).toMatchObject({ command: "paste", replace: false });
      return refused(page, "beatReplacementRequired", installed);
    });
    const desk = new DocumentDesk({ ...rust, submit });
    await desk.open("guitarDuo");
    const source = active(desk);
    await desk.open("piano");
    const target = active(desk);
    await source.passage("copy");
    await target.passage("paste");
    const relocated = confirmation(target);
    await target.perform({ do: "time", by: 1 });
    await target.resolveBars(true, relocated);
    expect(submit).toHaveBeenCalledTimes(2);

    await target.perform({ do: "extendBeats", by: -1 });
    const before = now(target);
    await target.passage("paste");
    expect(submit.mock.lastCall?.[0]).toMatchObject({
      action: {
        passage: {
          at: { onset: "0" },
          range: {
            from: { onset: "0" },
            to: { onset: "1" },
          },
        },
      },
    });
    const escaped = confirmation(target);
    await target.perform({ do: "cancel" });
    await target.resolveBars(true, escaped);
    expect(now(target).range).toBe(before.range);
    expect(now(target).page).toBe(before.page);
    expect(submit).toHaveBeenCalledTimes(3);

    await target.passage("paste");
    const changed = confirmation(target);
    await source.passage("copy");
    await target.resolveBars(true, changed);
    expect(submit).toHaveBeenCalledTimes(5);
    expect(now(target).barNotice).toMatch(/Copied beats changed/);
    expect(now(target).range).toBe(before.range);
  } finally {
    rust.end();
  }
});

test("a checked changed-slot refusal allows deliberate Copy with the refreshed comparison only", async () => {
  const rust = startRust();
  const foreign = { token: `foreign:${"e".repeat(32)}`, count: 2 };
  try {
    const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
      const page = await rust.read(intent.session, request);
      if (submit.mock.calls.length === 2) return refused(page, "beatClipboardChanged", foreign);
      return copied(intent, page);
    });
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitarDuo");
    await editor.passage("copy");
    await editor.passage("paste");
    expect(editor.hasPassageClipboard()).toBe(true);
    expect(editor.canPassage("paste")).toBe(false);
    await editor.passage("paste");
    expect(submit).toHaveBeenCalledTimes(2);
    await editor.passage("copy");
    expect(submit.mock.lastCall?.[0].action).toMatchObject({
      do: "beats",
      passage: { command: "copy", previous: foreign.token },
    });
    expect(editor.canPassage("paste")).toBe(true);
  } finally {
    rust.end();
  }
});

test("a stale confirmed Paste publishes the current grid without sending replacement at a new revision", async () => {
  const rust = startRust();
  try {
    let clip: BeatClipboard | null = null;
    const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
      const page = await rust.read(intent.session, request);
      if (intent.action.do !== "beats") throw new Error("Unexpected bar action.");
      const { passage } = intent.action;
      if (passage.command === "copy") {
        const answer = copied(intent, page);
        clip = answer.beatClipboard ?? null;
        return answer;
      }
      if (passage.command !== "paste") throw new Error("Unexpected passage action.");
      if (!passage.replace) return refused(page, "beatReplacementRequired", clip);
      const bar = passage.at.bar;
      const edit = await rust.submit(
        { ...intent, operation: "e".repeat(32), action: { do: "bars", command: "insertAfter", from: bar, to: bar } },
        request,
      );
      return { reply: { result: "stale", current: edit.page.score.revision }, page: edit.page, beatClipboard: clip };
    });
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitarDuo");
    await editor.passage("copy");
    const before = now(editor);
    await editor.passage("paste");
    await editor.resolveBars(true, confirmation(editor));
    const [, first, second] = submit.mock.calls;
    expect(submit).toHaveBeenCalledTimes(3);
    expect(second?.[0].operation).not.toBe(first?.[0].operation);
    expect(second?.[0]).toMatchObject({
      expected: first?.[0].expected,
      action: { passage: { at: { onset: "0" }, replace: true } },
    });
    expect(now(editor).page.score.measureCount).toBe(before.page.score.measureCount + 1);
    expect(now(editor).barNotice).toMatch(/not be verified/);
    expect(editor.documentCloseBlock()).toBeNull();
  } finally {
    rust.end();
  }
});

test("a malformed technique projection cannot displace the correct exact retry, active tone or one Undo/Redo", async () => {
  const rust = startRust();
  try {
    let notes: readonly string[] = [];
    const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
      if (intent.action.do !== "beats") return rust.submit(intent, request);
      expect(intent.action.passage).toMatchObject({
        command: "technique",
        technique: "setPalmMute",
        enabled: true,
        range: { from: { onset: "0" }, to: { onset: "1" } },
      });
      const answer = await rust.submit(
        { ...intent, action: { do: "edit", edits: notes.map((note) => ({ do: "setPalmMute", note, enabled: true })) } },
        request,
      );
      if (submit.mock.calls.length === 1) {
        return {
          ...answer,
          page: {
            ...answer.page,
            stops: answer.page.stops.filter(({ onset, number }) => onset !== "0" || number !== 1),
            caret: 0,
          },
        };
      }
      return answer;
    });
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitarDuo");
    const { score } = now(editor).page;
    const staff = score.parts[1]?.staves[0]?.staff;
    if (!staff) throw new Error("Missing second guitar.");
    await editor.selectTrack(staff, score);
    await editor.perform({ do: "time", by: 1 });
    await editor.perform({ do: "line", by: -1 });
    await editor.perform({ do: "digit", digit: 3 });
    await editor.perform({ do: "confirm" });
    await editor.perform({ do: "extendBeats", by: -1 });
    const original = now(editor);
    const { range } = original;
    if (range?.kind !== "beats") throw new Error("Missing backwards selection.");
    const voice = original.page.score.parts[1]?.staves[0]?.bars[0]?.voices[0];
    notes = voice?.cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes.map(({ note }) => note) : [])) ?? [];
    expect(notes).toHaveLength(3);
    submit.mockClear();
    await editor.passage("setPalmMute");
    expect(now(editor).page).toBe(original.page);
    expect(now(editor).barNotice).toMatch(/unknown/);
    expect(editor.documentSwitchBlock()).toMatch(/unknown/);
    await editor.perform({ do: "confirm" });
    expect(submit).toHaveBeenCalledTimes(2);
    expect(submit.mock.calls[0]).toEqual(submit.mock.calls[1]);
    const after = now(editor);
    expect(after.selected).toBe(original.selected);
    expect(after.range).toMatchObject({
      anchor: range.anchor,
      focus: range.focus,
      revision: after.page.score.revision,
    });
    expect(after.page.score.revision).toBe(String(BigInt(original.page.score.revision) + 1n));
    const cell = currentCell(after);
    expect(cell.kind === "notes" && cell.notes.map(({ palmMute }) => palmMute)).toEqual([true, true]);
    await editor.perform({ do: "undo" });
    expect(currentCell(now(editor))).toMatchObject({ kind: "notes", notes: [{ note: notes[0] }] });
    expect(now(editor).page.canRedo).toBe(true);
    await editor.perform({ do: "redo" });
    const redone = currentCell(now(editor));
    expect(redone.kind === "notes" && redone.notes.every(({ palmMute }) => palmMute)).toBe(true);
  } finally {
    rust.end();
  }
});

test.each(["closedSession", "projectUncertain"])(
  "a checked %s retires recovery even while an earlier attempt is still pending",
  async (reason) => {
    const rust = tabbedScores();
    try {
      const entered = deferred<void>();
      const old = deferred<Submitted>();
      const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
        if (submit.mock.calls.length === 1) {
          entered.resolve();
          return old.promise;
        }
        if (submit.mock.calls.length === 2) throw new CallError(reason, "The owner is unavailable.");
        return copied(intent, await rust.read(intent.session, request));
      });
      const desk = new DocumentDesk({ ...rust, submit });
      await desk.open("guitarDuo");
      const source = active(desk);
      await desk.open("guitarDuo");
      const other = active(desk);
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
      const copy = source.passage("copy");
      await entered.promise;
      await vi.advanceTimersByTimeAsync(5001);
      await copy;
      await source.perform({ do: "confirm" });
      expect(submit.mock.calls[0]).toEqual(submit.mock.calls[1]);
      expect(source.documentSwitchBlock()).toBeNull();
      expect(source.documentCloseBlock()).toBeNull();
      expect(source.canPassage("copy")).toBe(false);
      expect(other.canPassage("paste")).toBe(false);
      expect(other.canPassage("copy")).toBe(true);
      if (reason === "projectUncertain") expect(source.project().status).toBe("uncertain");
      await other.passage("copy");
      const first = submit.mock.calls[0]?.[0];
      if (!first) throw new Error("Missing recovery intent.");
      old.resolve(copied(first, now(source).page));
      await Promise.resolve();
      expect(other.canPassage("paste")).toBe(true);
    } finally {
      vi.useRealTimers();
      rust.end();
    }
  },
);

test("a retired drawing, buffered fret and empty caret cannot turn into a whole-bar edit", async () => {
  const rust = startRust();
  try {
    const submit = vi.fn(rust.submit);
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitarDuo");
    let mounted = true;
    const copy = editor.passage("copy", () => mounted);
    mounted = false;
    await copy;
    expect(submit).not.toHaveBeenCalled();
    expect(editor.hasPassageClipboard()).toBe(false);
    expect(now(editor).barNotice).toMatch(/not be verified/);
    await editor.perform({ do: "digit", digit: 1 });
    await editor.passage("cut");
    expect(now(editor).typed).toBe("1");
    expect(submit).not.toHaveBeenCalled();
    await editor.perform({ do: "cancel" });
    await editor.perform({ do: "time", by: 1 });
    expect(currentCell(now(editor)).kind).toBe("space");
    await editor.passage("cut");
    expect(submit).not.toHaveBeenCalled();
    await editor.bars("copy");
    expect(submit).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({
        action: expect.objectContaining({
          do: "bars",
          command: "copy",
        }),
      }),
      expect.anything(),
    );
  } finally {
    rust.end();
  }
});

test("a newer checked stale response fences a hung earlier write without changing its envelope", async () => {
  const rust = startRust();
  try {
    const entered = deferred<void>();
    const hung = deferred<Submitted>();
    const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
      if (submit.mock.calls.length === 1) {
        entered.resolve();
        return hung.promise;
      }
      if (intent.action.do !== "beats" || intent.action.passage.command !== "clear") throw new Error("Expected Clear.");
      const page = await rust.read(intent.session, request);
      const bar = intent.action.passage.range.from.bar;
      const edited = await rust.submit(
        {
          ...intent,
          operation: "d".repeat(32),
          action: {
            do: "bars",
            command: "insertAfter",
            from: bar,
            to: bar,
          },
        },
        request,
      );
      expect(edited.page.score.revision).not.toBe(page.score.revision);
      return { reply: { result: "stale", current: edited.page.score.revision }, page: edited.page };
    });
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitarDuo");
    const original = now(editor).page;
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const clear = editor.passage("clear");
    await entered.promise;
    await vi.advanceTimersByTimeAsync(5001);
    await clear;
    expect(editor.documentSwitchBlock()).toMatch(/unknown/);
    await editor.perform({ do: "confirm" });
    expect(submit).toHaveBeenCalledTimes(2);
    expect(submit.mock.calls[0]).toEqual(submit.mock.calls[1]);
    expect(now(editor).page.score.measureCount).toBe(original.score.measureCount + 1);
    expect(editor.documentCloseBlock()).toBeNull();
  } finally {
    vi.useRealTimers();
    rust.end();
  }
});

test("a replayed Copy with a different current slot fences bare bar paste and preserves a deliberate bar range", async () => {
  const rust = startRust();
  const foreign = { token: `foreign:${"e".repeat(32)}`, count: 1 };
  try {
    let copies = 0;
    const submit = vi.fn(async (intent: Intent, request: PageRequest): Promise<Submitted> => {
      if (intent.action.do !== "beats") return rust.submit(intent, request);
      copies += 1;
      if (copies === 1) throw new Error("No copy reply.");
      const answer = copied(intent, await rust.read(intent.session, request));
      return copies === 2 ? { ...answer, beatClipboard: foreign } : answer;
    });
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitarDuo");
    await editor.bars("copy");
    const before = now(editor).page.clipboard;
    expect(editor.canPasteBars()).toBe(true);
    await editor.passage("copy");
    await editor.perform({ do: "confirm" });
    expect(submit.mock.calls[1]).toEqual(submit.mock.calls[2]);
    expect(editor.hasPassageClipboard()).toBe(true);
    expect(editor.canPassage("paste")).toBe(false);
    expect(editor.canPasteBars()).toBe(false);
    await editor.passage("paste");
    await editor.bars("paste");
    expect(submit).toHaveBeenCalledTimes(3);
    const { score } = now(editor).page;
    const bar = score.measures[1];
    if (!bar) throw new Error("Missing destination bar.");
    await editor.selectBars(bar, bar, score);
    expect(editor.canPasteBars()).toBe(true);
    expect(now(editor).page.clipboard).toEqual(before);
    editor.clearRange();
    await editor.perform({ do: "time", by: -1 });
    await editor.perform({ do: "goto", bar: 1 });
    await editor.passage("copy");
    expect(submit.mock.lastCall?.[0].action).toMatchObject({
      do: "beats",
      passage: { command: "copy", previous: foreign.token },
    });
    expect(editor.canPassage("paste")).toBe(true);
  } finally {
    rust.end();
  }
});
