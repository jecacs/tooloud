import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { currentStop, Editor } from "../src/editor/editor.ts";
import { CallError } from "../src/session/port.ts";
import type { Intent, PageRequest, Submitted } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

function state(editor: Editor) {
  const state = editor.state();
  if (!state) throw new Error("The score did not open.");
  return state;
}

function draft(editor: Editor) {
  const basis = editor.beginSection(state(editor));
  if (!basis) throw new Error("The section draft did not open.");
  return basis;
}

async function duo(editor: Editor) {
  await editor.open("guitarDuo");
  const other = state(editor).page.score.parts[1]?.staves[0]?.staff;
  if (!other) throw new Error("Missing second guitar.");
  expect(await editor.selectTrack(other, state(editor).page.score)).toBe(true);
  await editor.perform({ do: "goto", bar: 2 });
  await editor.perform({ do: "time", by: 1 });
  expect(currentStop(state(editor))).toMatchObject({ number: 2, beat: "2", event: null });
}

test("a draft stays with its revision and original measure when a bar is inserted before it", async () => {
  const sent: Intent[] = [];
  let insertion: Submitted["reply"] | undefined;
  const submit = async (intent: Intent, request: PageRequest) => {
    sent.push(intent);
    if (sent.length === 1) {
      const current = draftBasis.at;
      const inserted = await rust.submit(
        {
          ...intent,
          operation: "00000000000000000000000000000001",
          action: { do: "bars", command: "insertBefore", from: current, to: current },
        },
        request,
      );
      insertion = inserted.reply;
    }
    return rust.submit(intent, request);
  };
  const editor = new Editor({ ...rust, submit });
  await duo(editor);
  const draftBasis = draft(editor);
  expect(draftBasis.at.number).toBe(2);
  expect(draftBasis.revision).toBe("1");

  expect(await editor.applySection(draftBasis, "Verse")).toMatchObject({ kind: "conflict" });
  expect(insertion).toMatchObject({ result: "done", revision: "2" });
  expect(sent).toHaveLength(1);
  expect(state(editor).page.score.measures.find(({ measure }) => measure === draftBasis.at.measure)).toMatchObject({
    number: 3,
  });
  expect(
    state(editor)
      .page.score.measures.map(({ section }) => section)
      .filter(Boolean),
  ).toEqual([]);
  expect(await editor.applySection(draftBasis, "Verse")).toMatchObject({ kind: "conflict" });
  expect(sent).toHaveLength(1);
  expect(editor.finishSection(draftBasis)).toBe(true);

  await editor.perform({ do: "goto", bar: 2 });
  const next = draft(editor);
  expect(next.at.measure).not.toBe(draftBasis.at.measure);
  expect(next.at.number).toBe(2);
  expect(await editor.applySection(draftBasis, "Wrong")).toMatchObject({ kind: "refused" });
  expect(await editor.applySection(next, "Verse")).toEqual({ kind: "applied" });
  expect(state(editor).page.score.measures.find(({ number }) => number === 2)?.section).toBe("Verse");
  expect(
    state(editor).page.score.measures.find(({ measure }) => measure === draftBasis.at.measure)?.section,
  ).toBeUndefined();
  expect(editor.finishSection(next)).toBe(true);
});

test("a mismatched bar address and invalid label cannot use the draft or create an edit", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await duo(editor);
  const original = state(editor);
  const basis = draft(editor);
  const forged = { ...basis, at: { ...basis.at, number: 1 } };
  expect(await editor.applySection(forged, "Verse")).toMatchObject({ kind: "refused" });
  expect(await editor.applySection(basis, "🎸".repeat(33))).toMatchObject({ kind: "refused" });
  expect(await editor.applySection(basis, "")).toMatchObject({ kind: "refused" });
  expect(submit).not.toHaveBeenCalled();
  expect(editor.finishSection(basis)).toBe(true);

  // The strict session command also checks the ID-number pair independently of the editor.
  const stop = currentStop(original);
  const refused = await rust.submit(
    {
      session: basis.session,
      expected: basis.revision,
      operation: "00000000000000000000000000000001",
      action: { do: "edit", edits: [{ do: "setSection", at: forged.at, label: "Verse" }] },
    },
    {
      first: 1,
      count: 16,
      step: original.step,
      staff: original.page.staff,
      voice: original.page.voice,
      caret: { measure: stop.measure, onset: stop.onset },
    },
  );
  expect(refused).toMatchObject({
    reply: { result: "refused", refusal: { reason: "invalidBarSelection" } },
    page: { score: { revision: basis.revision }, canUndo: false },
  });
  expect(refused.page.score.measures.map(({ section }) => section).filter(Boolean)).toEqual([]);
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

test("only Check can consume the late receipt for the exact submitted label and caret", async () => {
  const first = deferred<Submitted>();
  const second = deferred<Submitted>();
  const pending = [first, second];
  const submit = vi.fn(
    (intent: Intent, request: PageRequest) => pending.shift()?.promise ?? rust.submit(intent, request),
  );
  const editor = new Editor({ ...rust, submit });
  await duo(editor);
  const original = state(editor);
  const position = currentStop(original);
  const basis = draft(editor);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const applying = editor.applySection(basis, "Verse");
    await vi.advanceTimersByTimeAsync(10_001);
    expect(await applying).toMatchObject({ kind: "uncertain" });
    expect(submit).toHaveBeenCalledTimes(2);
    const firstCall = submit.mock.calls[0];
    const secondCall = submit.mock.calls[1];
    if (!firstCall || !secondCall) throw new Error("Missing same-operation retry.");
    expect(secondCall[0]).toBe(firstCall[0]);
    expect(secondCall[1]).toBe(firstCall[1]);
    expect(firstCall[0].action).toEqual({ do: "edit", edits: [{ do: "setSection", at: basis.at, label: "Verse" }] });
    expect(firstCall[1].caret).toEqual({ measure: position.measure, onset: position.onset });

    expect(editor.finishSection(basis)).toBe(false);
    expect(await editor.applySection(basis, "Replacement")).toMatchObject({ kind: "uncertain" });
    await expect(editor.open("guitar")).rejects.toThrow("section marker");
    expect(submit).toHaveBeenCalledTimes(2);

    first.resolve(await rust.submit(...firstCall));
    await vi.advanceTimersByTimeAsync(0);
    expect(state(editor).page).toBe(original.page);
    expect(await editor.checkSection(basis)).toEqual({ kind: "applied" });
    expect(submit).toHaveBeenCalledTimes(2);
    expect(currentStop(state(editor))).toEqual(position);
    expect(state(editor).page.staff).toBe(original.page.staff);
    expect(state(editor).view).toBe(original.view);
    expect(state(editor).page.score.measures.find(({ number }) => number === 2)?.section).toBe("Verse");
    expect(editor.finishSection(basis)).toBe(true);
    await editor.open("guitar");
    second.reject(new CallError("closedSession", "The earlier score closed."));
    await vi.advanceTimersByTimeAsync(0);
    expect(state(editor).page.score.session).not.toBe(basis.session);
    expect(editor.sectionAvailable()).toBe(true);
  } finally {
    vi.useRealTimers();
  }
});
