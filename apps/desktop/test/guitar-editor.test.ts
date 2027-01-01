import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { currentStop, Editor, guitarStructureSupported, selectedNote, voiceNumbers } from "../src/editor/editor.ts";
import { CallError } from "../src/session/port.ts";
import type { Page, StructureAction, Submitted } from "../src/session/protocol.ts";
import { deferred, enterFret, operation, requestFor, state, structure } from "./guitar-test.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => {
  vi.useRealTimers();
  rust.end();
});

function part(editor: Editor, at: number) {
  const found = state(editor).page.score.parts[at];
  if (!found?.staves[0]) throw new Error("Missing guitar.");
  return { ...found, staff: found.staves[0].staff };
}

async function apply(editor: Editor, action: StructureAction) {
  const { draft, result } = await structure(editor, action);
  expect(result).toEqual({ kind: "applied" });
  expect(editor.finishStructure(draft)).toBe(true);
}

test("adding and moving electric 9 and electric 6 preserves each owner's notes and preview handle", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  const first = part(editor, 0);
  const second = part(editor, 1);
  const original = selectedNote(state(editor));
  expect(guitarStructureSupported(state(editor))).toBe(true);
  const firstPreview = editor.trackPreview(state(editor).page.score, first.part);
  await apply(editor, { do: "addGuitar", part: first.part, preset: "electricGuitar9" });
  const nine = part(editor, 2);
  expect(nine.instrument).toMatchObject({ electricGuitar: true, highestFret: 24, capo: 0 });
  expect(nine.instrument.kind === "fretted" && nine.instrument.strings).toHaveLength(9);
  await apply(editor, { do: "addGuitar", part: nine.part, preset: "electricGuitar6" });
  const six = part(editor, 3);
  expect(six.instrument.kind === "fretted" && six.instrument.strings).toHaveLength(6);
  const preview = editor.trackPreview(state(editor).page.score, six.part);
  await enterFret(editor, 5);
  const entered = selectedNote(state(editor));
  await apply(editor, { do: "movePart", part: six.part, direction: "up" });
  expect(state(editor).page.score.parts.map((track) => track.part)).toEqual([
    first.part,
    second.part,
    six.part,
    nine.part,
  ]);
  expect(state(editor).page.staff).toBe(six.staff);
  expect(selectedNote(state(editor))).toEqual(entered);
  expect(editor.trackPreview(state(editor).page.score, six.part)).toBe(preview);
  expect(editor.trackPreview(state(editor).page.score, first.part)).toBe(firstPreview);
  expect(editor.beginStructure(state(editor), { do: "deletePart", part: six.part, confirmed: false })).toBeNull();
  await apply(editor, { do: "deletePart", part: six.part, confirmed: true });
  expect(state(editor).page).toMatchObject({ staff: nine.staff, voice: 1 });
  expect(editor.trackPreview(state(editor).page.score, six.part)).toBeUndefined();
  await editor.perform({ do: "undo" });
  expect(part(editor, 2).part).toBe(six.part);
  expect(editor.trackPreview(state(editor).page.score, six.part)).not.toBe(preview);
  await editor.selectTrack(first.staff, state(editor).page.score);
  expect(selectedNote(state(editor))).toEqual(original);
});

test("the draft freezes its named action and refuses stale placement without dispatch", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitarDuo");
  const first = part(editor, 0);
  const second = part(editor, 1);
  const before = state(editor);
  const action = { do: "deletePart", part: first.part, confirmed: true } as const;
  const draft = editor.beginStructure(before, action);
  if (!draft) throw new Error("Missing deletion draft.");
  expect(Reflect.set(action, "part", second.part)).toBe(true);
  expect(draft.action).toMatchObject({ part: first.part });
  expect(Object.isFrozen(draft.action)).toBe(true);
  expect(await editor.selectTrack(second.staff, before.page.score)).toBe(false);
  expect(await editor.applyStructure(draft, () => false)).toMatchObject({ kind: "conflict" });
  expect(submit).not.toHaveBeenCalled();
  expect(editor.finishStructure(draft)).toBe(true);
  await apply(editor, { do: "deletePart", part: first.part, confirmed: true });
  expect(state(editor).page.staff).toBe(second.staff);
  expect(editor.beginStructure(state(editor), { do: "deletePart", part: second.part, confirmed: true })).toBeNull();
});

test("lost Delete acknowledgement after host Undo settles its historical receipt and preserves the restored document", async () => {
  const submit = vi.fn<RustPort["submit"]>();
  submit.mockImplementation(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitarDuo");
  const first = part(editor, 0);
  const second = part(editor, 1);
  await editor.selectTrack(second.staff, state(editor).page.score);
  await apply(editor, { do: "addVoice", staff: second.staff, voice: 4 });
  await enterFret(editor, 5);
  const note = selectedNote(state(editor));
  const prior = state(editor);
  submit.mockClear();
  let restored: Submitted | undefined;
  submit.mockImplementationOnce(async (intent, page) => {
    const deleted = await rust.submit(intent, page);
    expect(deleted.page.staff).toBe(first.staff);
    expect(deleted.page.voice).toBe(1);
    restored = await rust.submit(
      {
        session: intent.session,
        expected: deleted.page.score.revision,
        operation: operation(),
        action: { do: "undo" },
      },
      requestFor(deleted.page),
    );
    throw new Error("The Delete reply was lost after acceptance.");
  });
  const { draft, result } = await structure(editor, { do: "deletePart", part: second.part, confirmed: true });
  expect(result).toMatchObject({ kind: "conflict" });
  expect(restored?.reply.result).toBe("done");
  expect(submit).toHaveBeenCalledTimes(2);
  expect(submit.mock.calls[0]?.[0]).toBe(submit.mock.calls[1]?.[0]);
  expect(submit.mock.calls[0]?.[1]).toBe(submit.mock.calls[1]?.[1]);
  expect(state(editor).page).toMatchObject({
    voice: 4,
    staff: second.staff,
    canRedo: true,
    lastOperation: restored?.page.lastOperation,
  });
  expect(state(editor).page.score.parts).toEqual(prior.page.score.parts);
  expect(selectedNote(state(editor))).toEqual(note);
  expect(editor.finishStructure(draft)).toBe(true);
  await editor.perform({ do: "redo" });
  expect(state(editor).page.score.parts).toHaveLength(1);
});

test.each(["duplicate part", "default voice", "receipt shape"])(
  "malformed %s cannot settle an unverified topology",
  async (variant) => {
    let corrupt = true;
    const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
      const answer = await rust.submit(intent, request);
      if (!corrupt || answer.reply.result !== "done" || answer.reply.change.kind !== "edited") return answer;
      const { page, reply } = answer;
      if (variant === "receipt shape")
        return { page, reply: { ...reply, change: { ...reply.change, notes: ["unexpected"] } } };
      if (variant === "default voice") return { ...answer, page: { ...page, voice: 1 } };
      const first = page.score.parts[0];
      const second = page.score.parts[1];
      if (!first || !second) throw new Error("Missing second malformed fixture part.");
      return {
        ...answer,
        page: { ...page, score: { ...page.score, parts: [first, { ...second, part: first.part }] } },
      };
    });
    const editor = new Editor({
      ...rust,
      submit,
      read: async (session, request) => {
        const page = await rust.read(session, request);
        return corrupt ? { ...page, lastOperation: null } : page;
      },
    });
    await editor.open("guitarDuo");
    const before = state(editor);
    const { draft, result } = await structure(editor, { do: "addVoice", staff: before.page.staff, voice: 4 });
    expect(result).toMatchObject({ kind: "uncertain" });
    expect(state(editor)).toBe(before);
    expect(editor.finishStructure(draft)).toBe(false);
    expect(editor.documentSwitchBlock()).toMatch(/track or voice change/);
    corrupt = false;
    expect(await editor.checkStructure(draft)).toEqual({ kind: "applied" });
    expect(submit.mock.calls[2]?.[0]).toBe(submit.mock.calls[0]?.[0]);
    expect(editor.finishStructure(draft)).toBe(true);
    expect(voiceNumbers(state(editor))).toEqual([1, 4]);
  },
);

test("a saturated exact submission rejects cancellation and can be checked after one attempt settles", async () => {
  const first = deferred<Submitted>();
  const second = deferred<Submitted>();
  const answers = [first, second];
  const submit = vi.fn<RustPort["submit"]>(
    (intent, request) => answers.shift()?.promise ?? rust.submit(intent, request),
  );
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  const before = state(editor);
  const draft = editor.beginStructure(before, { do: "addVoice", staff: before.page.staff, voice: 4 });
  if (!draft) throw new Error("Missing voice draft.");
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const applying = editor.applyStructure(draft, () => true);
  await vi.advanceTimersByTimeAsync(10_001);
  expect(await applying).toMatchObject({ kind: "uncertain" });
  expect(editor.finishStructure(draft)).toBe(false);
  expect(await editor.checkStructure(draft)).toMatchObject({ kind: "uncertain" });
  expect(submit).toHaveBeenCalledTimes(2);
  first.reject(new Error("The first transport stopped waiting."));
  await vi.advanceTimersByTimeAsync(0);
  expect(await editor.checkStructure(draft)).toEqual({ kind: "applied" });
  expect(submit.mock.calls[2]?.[0]).toBe(submit.mock.calls[0]?.[0]);
  expect(submit.mock.calls[2]?.[1]).toBe(submit.mock.calls[0]?.[1]);
  expect(editor.finishStructure(draft)).toBe(true);
  second.reject(new CallError("closedSession", "The original transport closed."));
  await vi.advanceTimersByTimeAsync(0);
  expect(currentStop(state(editor)).measure).toBe(currentStop(before).measure);
  expect(editor.structureAvailable()).toBe(true);
});

test("eight tracks is the admission limit and deleting the final row selects its predecessor", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  expect(await editor.selectTrack(part(editor, 1).staff, state(editor).page.score)).toBe(true);
  for (let index = 1; index < 7; index += 1) {
    await apply(editor, { do: "addGuitar", part: part(editor, index).part, preset: "guitar" });
  }
  const last = part(editor, 7);
  expect(editor.beginStructure(state(editor), { do: "addGuitar", part: last.part, preset: "guitar" })).toBeNull();
  expect(editor.beginStructure(state(editor), { do: "movePart", part: last.part, direction: "down" })).toBeNull();
  await apply(editor, { do: "deletePart", part: last.part, confirmed: true });
  expect(state(editor).page).toMatchObject({ staff: part(editor, 6).staff, voice: 1 });
});

test.each(["closedSession", "projectUncertain"])("a checked %s retires the structural submission", async (reason) => {
  const submit = vi.fn<RustPort["submit"]>(async () => {
    throw new CallError(reason, "The owning score cannot answer.");
  });
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitar");
  const { draft, result } = await structure(editor, { do: "addVoice", staff: state(editor).page.staff, voice: 4 });
  expect(result).toMatchObject({ kind: "blocked" });
  expect(editor.finishStructure(draft)).toBe(true);
  expect(editor.structureAvailable()).toBe(false);
  expect(editor.project().status).toBe(reason === "projectUncertain" ? "uncertain" : "ready");
  expect(submit).toHaveBeenCalledTimes(1);
});

test("a refusal on an overlapping retry cannot retire an earlier unanswered Delete", async () => {
  const first = deferred<Submitted>();
  const submit = vi.fn<RustPort["submit"]>();
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitarDuo");
  const before = state(editor);
  submit
    .mockImplementationOnce(() => first.promise)
    .mockResolvedValueOnce({
      page: before.page,
      reply: { result: "refused", refusal: { reason: "denied", message: "Deletion refused.", choices: [] } },
    });
  const draft = editor.beginStructure(before, { do: "deletePart", part: part(editor, 0).part, confirmed: true });
  if (!draft) throw new Error("Missing Delete draft.");
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const applying = editor.applyStructure(draft, () => true);
  await vi.advanceTimersByTimeAsync(5001);
  expect(await applying).toMatchObject({ kind: "uncertain" });
  expect(editor.finishStructure(draft)).toBe(false);
  const original = submit.mock.calls[0];
  if (!original) throw new Error("Missing original submission.");
  first.resolve(await rust.submit(...original));
  await vi.advanceTimersByTimeAsync(0);
  expect(await editor.checkStructure(draft)).toEqual({ kind: "applied" });
  expect(editor.finishStructure(draft)).toBe(true);
  expect(state(editor).page.score.parts).toHaveLength(1);
});

test.each([
  "undo added voice",
  "undo added track",
  "unusable preferred track",
  "redo deleted track",
  "uncommitted history",
] as const)("Escape reconciles %s with checked reads and leaves a writable lane", async (scenario) => {
  let lost: "undo" | "redo" | null = null;
  const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
    if (intent.action.do === lost && scenario === "uncommitted history") throw new Error("Request never arrived.");
    const answer = await rust.submit(intent, request);
    if (intent.action.do === lost) {
      expect(answer.reply.result).toBe("done");
      throw new Error("The result did not reach the editor.");
    }
    return answer;
  });
  let invalidStaff: string | null = null;
  const read = vi.fn<RustPort["read"]>(async (session, request) => {
    const page = await rust.read(session, request);
    return lost && invalidStaff && request.staff === invalidStaff ? { ...page, stops: [] } : page;
  });
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitarDuo");
  const first = part(editor, 0);
  const second = part(editor, 1);
  await editor.selectTrack(second.staff, state(editor).page.score);
  if (scenario === "unusable preferred track") invalidStaff = second.staff;
  if (scenario === "undo added track" || scenario === "unusable preferred track") {
    await apply(editor, { do: "addGuitar", part: second.part, preset: "electricGuitar9" });
  } else if (scenario === "redo deleted track") {
    await apply(editor, { do: "deletePart", part: second.part, confirmed: true });
    await editor.perform({ do: "undo" });
    await editor.selectTrack(second.staff, state(editor).page.score);
  } else {
    await apply(editor, { do: "addVoice", staff: second.staff, voice: 4 });
  }
  await editor.perform({ do: "goto", bar: 3 });
  await editor.perform({ do: "time", by: 1 });
  const before = state(editor);
  lost = scenario === "redo deleted track" ? "redo" : "undo";
  submit.mockClear();
  read.mockClear();
  await editor.perform({ do: lost });
  expect(state(editor).problem?.kind).toBe("lost");
  const [original] = submit.mock.calls;
  expect(submit).toHaveBeenCalledTimes(3);
  for (const [intent, request] of submit.mock.calls) {
    expect(intent).toBe(original?.[0]);
    expect(request).toBe(original?.[1]);
  }
  await editor.perform({ do: "cancel" });
  expect(submit).toHaveBeenCalledTimes(3);
  expect(read.mock.calls[0]).toEqual([before.page.score.session, original?.[1]]);
  const applied = scenario !== "uncommitted history";
  const landing = scenario === "redo deleted track" || scenario === "unusable preferred track" ? first : second;
  const after = state(editor);
  expect(after.page).toMatchObject({
    staff: landing.staff,
    voice: applied ? 1 : 4,
    canRedo: applied && lost === "undo",
    lastOperation: applied ? original?.[0].operation : before.page.lastOperation,
    score: { revision: String(BigInt(before.page.score.revision) + (applied ? 1n : 0n)) },
  });
  expect(currentStop(after)).toMatchObject({ measure: currentStop(before).measure, onset: "1" });
  if (scenario === "undo added track" || scenario === "unusable preferred track") {
    expect(read.mock.calls.map(([, request]) => [request.staff, request.voice])).toEqual([
      [before.page.staff, 1],
      [null, 1],
      [second.staff, 1],
    ]);
  }
  lost = null;
  await enterFret(editor, 7);
  expect(selectedNote(state(editor))).toMatchObject({ stop: { string: 1, fret: 7 } });
  expect(submit.mock.calls.at(-1)?.[1]).toMatchObject({ staff: after.page.staff, voice: after.page.voice });
});

test.each(["wrong staff", "wrong voice", "missing stop", "closed session"] as const)(
  "a lost Undo ignores a %s response and performs no additional write",
  async (scenario) => {
    let lost = false;
    let foreignStaff: string | undefined;
    const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
      const answer = await rust.submit(intent, request);
      if (lost) throw new Error("The Undo reply was lost.");
      return answer;
    });
    const read = vi.fn<RustPort["read"]>(async (session, request) => {
      if (lost && scenario === "closed session") throw new CallError("closedSession", "The owning score closed.");
      const page = await rust.read(session, request);
      if (lost && request.voice === 1) {
        if (scenario === "wrong staff" && foreignStaff) return rust.read(session, { ...request, staff: foreignStaff });
        if (scenario === "wrong voice") return { ...page, voice: 4 };
        if (scenario === "missing stop") return { ...page, stops: [] };
      }
      return page;
    });
    const editor = new Editor({ ...rust, submit, read });
    await editor.open("guitarDuo");
    foreignStaff = part(editor, 1).staff;
    await apply(editor, { do: "addVoice", staff: state(editor).page.staff, voice: 4 });
    if (scenario === "closed session") {
      await editor.bars("copy");
      expect(state(editor).page.clipboard?.token).toBeTruthy();
    }
    const before = state(editor);
    submit.mockClear();
    read.mockClear();
    lost = true;
    await editor.perform({ do: "undo" });
    expect(state(editor).problem?.kind).toBe("lost");
    await editor.perform({ do: "cancel" });
    expect(submit).toHaveBeenCalledTimes(3);
    expect(read).toHaveBeenCalledTimes(scenario === "closed session" ? 1 : 2);
    if (scenario === "closed session") {
      const { page, range, barNotice, problem } = state(editor);
      expect(page.score).toBe(before.page.score);
      expect(page).toMatchObject({
        canUndo: before.page.canUndo,
        canRedo: before.page.canRedo,
        lastOperation: before.page.lastOperation,
        clipboard: null,
      });
      expect(range).toBeNull();
      expect(barNotice).toMatch(/no longer available/i);
      expect(problem).toMatchObject({ kind: "refused", message: "The owning score closed." });
      await editor.perform({ do: "digit", digit: 8 });
      expect(submit).toHaveBeenCalledTimes(3);
      expect(read).toHaveBeenCalledOnce();
    } else {
      expect(state(editor).page).toBe(before.page);
      expect(state(editor).problem).toBeNull();
    }
  },
);

test("a delayed recovery read cannot publish a retired score while another score opens", async () => {
  const waiting = deferred<void>();
  const release = deferred<void>();
  let lost = false;
  const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
    const answer = await rust.submit(intent, request);
    if (lost) throw new Error("The Undo reply was lost.");
    return answer;
  });
  const read = vi.fn<RustPort["read"]>(async (session, request) => {
    const answer = await rust.read(session, request);
    if (lost && request.voice === 1) {
      waiting.resolve();
      await release.promise;
    }
    return answer;
  });
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitarDuo");
  await apply(editor, { do: "addVoice", staff: state(editor).page.staff, voice: 4 });
  const before = state(editor).page;
  const published: Page[] = [];
  const stop = editor.subscribe(() => published.push(state(editor).page));
  submit.mockClear();
  lost = true;
  try {
    await editor.perform({ do: "undo" });
    const cancellation = editor.perform({ do: "cancel" });
    await waiting.promise;
    const opening = editor.open("piano");
    release.resolve();
    await Promise.all([cancellation, opening]);
    expect(submit).toHaveBeenCalledTimes(3);
    expect(state(editor).score).toBe("piano");
    expect(published.some((page) => page.score.session === before.score.session && page !== before)).toBe(false);
  } finally {
    release.resolve();
    stop();
  }
});

function loseAcceptedUndo(dropping: () => boolean) {
  let observed: Page | undefined;
  const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
    const answer = await rust.submit(intent, request);
    if (dropping() && intent.action.do === "undo") {
      expect(answer.reply.result).toBe("done");
      observed = answer.page;
      throw new Error("The accepted Undo reply was lost.");
    }
    return answer;
  });
  const accepted = () => {
    if (!observed) throw new Error("Missing accepted Undo.");
    return observed;
  };
  return { submit, accepted };
}

function expectExactLostUndo(submit: ReturnType<typeof loseAcceptedUndo>["submit"]) {
  expect(submit).toHaveBeenCalledTimes(3);
  const [original] = submit.mock.calls;
  if (!original) throw new Error("Missing original Undo submission.");
  for (const [intent, request] of submit.mock.calls) {
    expect(intent).toBe(original[0]);
    expect(request).toBe(original[1]);
  }
  return original[0];
}

test.each(["newer preferred", "older preferred"] as const)(
  "lost track Undo recovery checks the %s projection against the default",
  async (scenario) => {
    let dropping = false;
    const { submit } = loseAcceptedUndo(() => dropping);
    const advance = operation();
    let defaultPage: Page | undefined;
    let preferredPage: Page | undefined;
    const read = vi.fn<RustPort["read"]>(async (session, request) => {
      if (!dropping) return rust.read(session, request);
      if (request.staff === null) {
        if (scenario === "older preferred") {
          preferredPage = await rust.read(session, { ...request, staff: second.staff });
          const answer = await rust.submit(
            {
              session,
              expected: preferredPage.score.revision,
              operation: advance,
              action: {
                do: "edit",
                edits: [{ do: "setSongMetadata", title: "Independent revision", artist: "", author: "" }],
              },
            },
            { ...request, staff: first.staff },
          );
          expect(answer.reply.result).toBe("done");
        }
        defaultPage = await rust.read(session, request);
        return defaultPage;
      }
      if (request.staff === second.staff && defaultPage) {
        if (scenario === "older preferred" && preferredPage) return preferredPage;
        const answer = await rust.submit(
          {
            session,
            expected: defaultPage.score.revision,
            operation: advance,
            action: { do: "deletePart", part: first.part, confirmed: true },
          },
          { ...request, staff: first.staff },
        );
        expect(answer.reply.result).toBe("done");
        preferredPage = await rust.read(session, request);
        return preferredPage;
      }
      return rust.read(session, request);
    });
    const editor = new Editor({ ...rust, submit, read });
    await editor.open("guitarDuo");
    const first = part(editor, 0);
    const second = part(editor, 1);
    await apply(editor, { do: "addGuitar", part: first.part, preset: "electricGuitar9" });
    await editor.perform({ do: "goto", bar: 3 });
    await editor.perform({ do: "time", by: 1 });
    const before = state(editor);
    submit.mockClear();
    read.mockClear();
    dropping = true;
    await editor.perform({ do: "undo" });
    expect(state(editor).problem?.kind).toBe("lost");
    await editor.perform({ do: "cancel" });
    const original = expectExactLostUndo(submit);
    expect(read.mock.calls.map(([, request]) => [request.staff, request.voice])).toEqual([
      [before.page.staff, 1],
      [null, 1],
      [second.staff, 1],
    ]);
    if (!defaultPage || !preferredPage) throw new Error("Both real Rust projections must have been observed.");
    const newerPreferred = scenario === "newer preferred";
    const live = newerPreferred ? preferredPage : defaultPage;
    expect(live.score.revision).toBe(String(BigInt(before.page.score.revision) + 2n));
    expect(live.lastOperation).toBe(advance);
    expect(live.lastOperation).not.toBe(original.operation);
    expect(state(editor).page).toEqual(live);
    expect(currentStop(state(editor))).toMatchObject({ measure: currentStop(before).measure, onset: "1" });
    expect(state(editor).page.staff).toBe(newerPreferred ? second.staff : first.staff);
    dropping = false;
    await enterFret(editor, 7);
    expect(selectedNote(state(editor))).toMatchObject({ stop: { string: 1, fret: 7 } });
    expect(submit.mock.calls.at(-1)?.[0].expected).toBe(live.score.revision);
    expect(submit.mock.calls.at(-1)?.[1]).toMatchObject({ staff: live.staff, voice: 1 });
  },
);

test.each(["on the restored staff", "on the default after a foreign reply"] as const)(
  "lost voice Undo recovery uses the live revision %s",
  async (scenario) => {
    let dropping = false;
    const { submit, accepted } = loseAcceptedUndo(() => dropping);
    let removed: Page | undefined;
    let restored: Page | undefined;
    const removeOperation = operation();
    const restoreOperation = operation();
    const read = vi.fn<RustPort["read"]>(async (session, request) => {
      if (!dropping) return rust.read(session, request);
      if (request.staff === second.staff && request.voice === 1 && !removed) {
        const undoPage = accepted();
        const answer = await rust.submit(
          {
            session,
            expected: undoPage.score.revision,
            operation: removeOperation,
            action: { do: "deletePart", part: second.part, confirmed: true },
          },
          requestFor(undoPage),
        );
        expect(answer.reply.result).toBe("done");
        removed = answer.page;
      } else if (request.staff === null && removed && !restored) {
        const answer = await rust.submit(
          {
            session,
            expected: removed.score.revision,
            operation: restoreOperation,
            action: { do: "undo" },
          },
          requestFor(removed),
        );
        expect(answer.reply.result).toBe("done");
        restored = answer.page;
      }
      const page = await rust.read(session, request);
      if (restored && request.staff === second.staff && scenario === "on the default after a foreign reply")
        return { ...page, score: { ...page.score, session: "foreign-session" } };
      return page;
    });
    const editor = new Editor({ ...rust, submit, read });
    await editor.open("guitarDuo");
    const first = part(editor, 0);
    const second = part(editor, 1);
    expect(await editor.selectTrack(second.staff, state(editor).page.score)).toBe(true);
    await apply(editor, { do: "addVoice", staff: second.staff, voice: 4 });
    await editor.perform({ do: "goto", bar: 3 });
    await editor.perform({ do: "time", by: 1 });
    const before = state(editor);
    submit.mockClear();
    read.mockClear();
    dropping = true;
    await editor.perform({ do: "undo" });
    expect(state(editor).problem?.kind).toBe("lost");
    await editor.perform({ do: "cancel" });
    const original = expectExactLostUndo(submit);
    expect(read.mock.calls.map(([, request]) => [request.staff, request.voice])).toEqual([
      [second.staff, 4],
      [second.staff, 1],
      [null, 1],
      [second.staff, 1],
    ]);
    const live = state(editor).page;
    expect(live).toMatchObject({
      staff: scenario === "on the restored staff" ? second.staff : first.staff,
      voice: 1,
      lastOperation: restoreOperation,
      score: { revision: String(BigInt(before.page.score.revision) + 3n) },
      canRedo: true,
    });
    expect(live.lastOperation).not.toBe(original.operation);
    expect(live.score.parts).toEqual(restored?.score.parts);
    expect(currentStop(state(editor))).toMatchObject({ measure: currentStop(before).measure, onset: "1" });
    dropping = false;
    await enterFret(editor, 7);
    expect(selectedNote(state(editor))).toMatchObject({ stop: { string: 1, fret: 7 } });
    expect(submit.mock.calls.at(-1)?.[0].expected).toBe(live.score.revision);
    expect(submit.mock.calls.at(-1)?.[1]).toMatchObject({ staff: live.staff, voice: live.voice });
  },
);

test("an Undo that retires the selected voice conflicts with a fresh structural draft", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitarDuo");
  const second = part(editor, 1);
  await editor.selectTrack(second.staff, state(editor).page.score);
  await apply(editor, { do: "addVoice", staff: second.staff, voice: 4 });
  await editor.perform({ do: "goto", bar: 2 });
  await editor.perform({ do: "time", by: 1 });
  const before = state(editor);
  const { measure, onset } = currentStop(before);
  const originalRequest = { ...requestFor(before.page), caret: { measure, onset } };
  const draft = editor.beginStructure(before, { do: "addVoice", staff: second.staff, voice: 3 });
  if (!draft) throw new Error("Missing structural draft.");
  const peer = await rust.submit(
    {
      session: draft.session,
      expected: draft.revision,
      operation: operation(),
      action: { do: "undo" },
    },
    originalRequest,
  );
  expect(peer.reply.result).toBe("done");
  submit.mockClear();
  expect(await editor.applyStructure(draft, () => true)).toMatchObject({ kind: "conflict" });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(submit.mock.calls[0]?.[1]).toEqual(originalRequest);
  expect(state(editor).page).toMatchObject({
    staff: second.staff,
    voice: 1,
    canRedo: true,
    lastOperation: peer.page.lastOperation,
  });
  expect(currentStop(state(editor))).toMatchObject({ measure: currentStop(before).measure, onset: "1" });
  expect(editor.finishStructure(draft)).toBe(true);
  await enterFret(editor, 7);
  expect(selectedNote(state(editor))).toMatchObject({ stop: { string: 1, fret: 7 } });
  expect(submit.mock.calls[1]?.[0].expected).toBe(peer.page.score.revision);
});

test.each(["before deadline", "after deadline"] as const)(
  "a typed scope rejection %s cannot settle an earlier outstanding exact attempt",
  async (timing) => {
    const first = deferred<Submitted>();
    const second = deferred<Submitted>();
    const submit = vi.fn<RustPort["submit"]>();
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitarDuo");
    const track = part(editor, 1);
    await editor.selectTrack(track.staff, state(editor).page.score);
    const before = state(editor);
    const draft = editor.beginStructure(before, { do: "movePart", part: track.part, direction: "up" });
    if (!draft) throw new Error("Missing move draft.");
    const competing = await rust.submit(
      {
        session: draft.session,
        expected: draft.revision,
        operation: operation(),
        action: { do: "deletePart", part: track.part, confirmed: true },
      },
      requestFor(before.page),
    );
    expect(competing.reply.result).toBe("done");
    submit.mockImplementation(rust.submit).mockImplementationOnce(() => first.promise);
    if (timing === "after deadline") submit.mockImplementationOnce(() => second.promise);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const applying = editor.applyStructure(draft, () => true);
    await vi.advanceTimersByTimeAsync(timing === "after deadline" ? 10_001 : 5_001);
    expect(await applying).toMatchObject({ kind: "uncertain" });
    expect(editor.finishStructure(draft)).toBe(false);
    expect(state(editor).page).toBe(before.page);
    expect(submit).toHaveBeenCalledTimes(2);
    const exact = submit.mock.calls[1];
    if (!exact) throw new Error("Missing exact retry.");
    expect(exact[0]).toBe(submit.mock.calls[0]?.[0]);
    expect(exact[1]).toBe(submit.mock.calls[0]?.[1]);
    if (timing === "after deadline") {
      await expect(
        rust.submit(...exact).catch((error: unknown) => {
          if (error instanceof Error) second.reject(error);
          throw error;
        }),
      ).rejects.toMatchObject({ reason: "unknownVoice" });
      await vi.advanceTimersByTimeAsync(0);
      expect(await editor.checkStructure(draft)).toMatchObject({ kind: "uncertain" });
      expect(editor.finishStructure(draft)).toBe(false);
      expect(submit).toHaveBeenCalledTimes(2);
    }
    first.reject(new Error("The original transport finally settled without a receipt."));
    await vi.advanceTimersByTimeAsync(0);
    expect(await editor.checkStructure(draft)).toMatchObject({ kind: "conflict" });
    expect(submit).toHaveBeenCalledTimes(2);
    expect(editor.finishStructure(draft)).toBe(true);
    expect(state(editor).page).toMatchObject({
      staff: competing.page.staff,
      voice: 1,
      lastOperation: competing.page.lastOperation,
    });
    await enterFret(editor, 7);
    expect(selectedNote(state(editor))).toMatchObject({ stop: { string: 1, fret: 7 } });
  },
);

test.each(["transport loss", "malformed read", "own operation read"] as const)(
  "%s is insufficient proof of a competing retirement",
  async (issue) => {
    let actionOperation: string | null = null;
    const submit = vi.fn<RustPort["submit"]>(async (intent, request) => {
      actionOperation = intent.operation;
      if (issue === "transport loss") throw new Error("The transport could not confirm dispatch.");
      return rust.submit(intent, request);
    });
    const read = vi.fn<RustPort["read"]>(async (session, request) => {
      const page = await rust.read(session, request);
      if (issue === "malformed read") return { ...page, voice: 4 };
      if (issue === "own operation read") return { ...page, lastOperation: actionOperation };
      return page;
    });
    const editor = new Editor({ ...rust, submit, read });
    await editor.open("guitarDuo");
    const track = part(editor, 0);
    const before = state(editor);
    const draft = editor.beginStructure(before, { do: "movePart", part: track.part, direction: "down" });
    if (!draft) throw new Error("Missing move draft.");
    const peer = await rust.submit(
      {
        session: draft.session,
        expected: draft.revision,
        operation: operation(),
        action: { do: "deletePart", part: track.part, confirmed: true },
      },
      requestFor(before.page),
    );
    expect(peer.reply.result).toBe("done");
    expect(await editor.applyStructure(draft, () => true)).toMatchObject({ kind: "uncertain" });
    expect(editor.finishStructure(draft)).toBe(false);
    expect(state(editor).page).toBe(before.page);
    expect(submit).toHaveBeenCalledTimes(issue === "transport loss" ? 2 : 1);
  },
);

test("a valid earlier receipt arriving during the scope read wins over a later typed rejection", async () => {
  const first = deferred<Submitted>();
  const accepted = deferred<Submitted>();
  const reading = deferred<void>();
  const release = deferred<void>();
  const submit = vi.fn<RustPort["submit"]>();
  const read = vi.fn<RustPort["read"]>(async (session, request) => {
    const page = await rust.read(session, request);
    reading.resolve();
    await release.promise;
    return page;
  });
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitarDuo");
  const before = state(editor);
  const draft = editor.beginStructure(before, { do: "addVoice", staff: before.page.staff, voice: 4 });
  if (!draft) throw new Error("Missing voice draft.");
  submit
    .mockImplementationOnce(async (intent, request) => {
      const answer = await rust.submit(intent, request);
      accepted.resolve(answer);
      return first.promise;
    })
    .mockRejectedValueOnce(new CallError("unknownName", "The retry returned a scope error."));
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const applying = editor.applyStructure(draft, () => true);
    const receipt = await accepted.promise;
    expect(receipt.reply.result).toBe("done");
    await vi.advanceTimersByTimeAsync(5001);
    await reading.promise;
    expect(editor.finishStructure(draft)).toBe(false);
    first.resolve(receipt);
    await vi.advanceTimersByTimeAsync(0);
    release.resolve();
    expect(await applying).toEqual({ kind: "applied" });
    expect(submit).toHaveBeenCalledTimes(2);
    expect(read).toHaveBeenCalledTimes(1);
    expect(state(editor).page).toMatchObject({ voice: 4, lastOperation: receipt.page.lastOperation });
    expect(editor.finishStructure(draft)).toBe(true);
  } finally {
    release.resolve();
  }
});

test("a rejected move settles after a competing Undo restores its original staff", async () => {
  const submit = vi.fn(rust.submit);
  const read = vi.fn(rust.read);
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitarDuo");
  const second = part(editor, 1);
  expect(await editor.selectTrack(second.staff, state(editor).page.score)).toBe(true);
  await editor.perform({ do: "goto", bar: 2 });
  await editor.perform({ do: "time", by: 1 });
  const original = state(editor);
  const { measure, onset } = currentStop(original);
  const originalRequest = { ...requestFor(original.page), caret: { measure, onset } };
  const draft = editor.beginStructure(original, { do: "movePart", part: second.part, direction: "up" });
  if (!draft) throw new Error("Missing move draft.");
  const deleted = await rust.submit(
    {
      session: draft.session,
      expected: draft.revision,
      operation: operation(),
      action: { do: "deletePart", part: second.part, confirmed: true },
    },
    originalRequest,
  );
  expect(deleted.reply.result).toBe("done");
  const restore = operation();
  let restored: Page | undefined;
  submit.mockImplementationOnce(async (intent, request) => {
    try {
      await rust.submit(intent, request);
    } catch (error) {
      expect(error).toMatchObject({ reason: "unknownVoice" });
      const undo = await rust.submit(
        {
          session: draft.session,
          expected: deleted.page.score.revision,
          operation: restore,
          action: { do: "undo" },
        },
        requestFor(deleted.page),
      );
      expect(undo.reply.result).toBe("done");
      restored = undo.page;
      throw error;
    }
    throw new Error("Rust accepted a fresh request to the retired staff.");
  });
  read.mockClear();
  expect(await editor.applyStructure(draft, () => true)).toMatchObject({ kind: "conflict" });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(submit.mock.calls[0]).toEqual([
    expect.objectContaining({ session: draft.session, expected: draft.revision, action: draft.action }),
    originalRequest,
  ]);
  expect(read.mock.calls).toEqual([[draft.session, originalRequest]]);
  const live = state(editor);
  expect(live.page).toMatchObject({
    staff: second.staff,
    voice: 1,
    lastOperation: restore,
    canRedo: true,
    score: { revision: String(BigInt(draft.revision) + 2n) },
  });
  expect(live.page.score.parts).toEqual(restored?.score.parts);
  expect(currentStop(live)).toMatchObject({ measure, onset });
  expect(editor.finishStructure(draft)).toBe(true);
  await enterFret(editor, 7);
  expect(selectedNote(state(editor))).toMatchObject({ stop: { string: 1, fret: 7 } });
  expect(submit.mock.calls[1]?.[0].expected).toBe(live.page.score.revision);
  expect(submit.mock.calls[1]?.[1]).toEqual(originalRequest);
});

test("a scope rejection at the unchanged revision cannot settle a draft", async () => {
  const submit = vi
    .fn<RustPort["submit"]>()
    .mockRejectedValue(new CallError("unknownVoice", "The request could not resolve the slot."));
  const read = vi.fn(rust.read);
  const editor = new Editor({ ...rust, submit, read });
  await editor.open("guitarDuo");
  const before = state(editor);
  const draft = editor.beginStructure(before, { do: "addVoice", staff: before.page.staff, voice: 4 });
  if (!draft) throw new Error("Missing voice draft.");
  expect(await editor.applyStructure(draft, () => true)).toMatchObject({ kind: "uncertain" });
  expect(await editor.checkStructure(draft)).toMatchObject({ kind: "uncertain" });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(read).toHaveBeenCalledTimes(2);
  expect(state(editor).page).toBe(before.page);
  expect(editor.finishStructure(draft)).toBe(false);
});
