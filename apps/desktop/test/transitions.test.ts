import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { currentBar, Editor, openingPage, selectedNote, transitionGesture } from "../src/editor/editor.ts";
import type { Intent, Page, Submitted } from "../src/session/protocol.ts";
import { DocumentDesk } from "../src/workspace/DocumentDesk.ts";
import { deferred, enterFret, operation, requestFor, startManagedRust, state } from "./guitar-test.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

async function pair(editor: Editor, ascending = true) {
  await editor.open("guitar");
  await writePair(editor, ascending);
}

async function writePair(editor: Editor, ascending = true) {
  await enterFret(editor, ascending ? 0 : 3);
  await editor.perform({ do: "time", by: 1 });
  await enterFret(editor, ascending ? 3 : 0);
  await editor.perform({ do: "edge", to: "first" });
}

function tones(editor: Editor) {
  return currentBar(state(editor)).voices[0]?.cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])) ?? [];
}

function gesture(editor: Editor, kind: "shiftSlide" | "legatoSlide" | "hammerOn" | "pullOff") {
  const request = transitionGesture(state(editor), kind);
  if (!request) throw new Error(`Missing ${kind} action.`);
  return request;
}

async function apply(editor: Editor, kind: Parameters<typeof gesture>[1]) {
  const request = gesture(editor, kind);
  await editor.perform(request, request.basis.page.score, () => true);
  return request;
}

test.each([true, false])(
  "slide and legato replace one exact pair, and only the appropriate hand gesture is offered (ascending %s)",
  async (ascending) => {
    const submit = vi.fn(rust.submit);
    const editor = new Editor({ ...rust, submit });
    await pair(editor, ascending);
    const [from, to] = tones(editor);
    if (!from || !to) throw new Error("Missing the fretted pair.");
    const allowed = ascending ? "hammerOn" : "pullOff";
    expect(selectedNote(state(editor))).toMatchObject({
      note: from.note,
      transitionCandidate: { note: to.note, ascending },
    });
    expect(transitionGesture(state(editor), ascending ? "pullOff" : "hammerOn")).toBeNull();

    for (const kind of ["shiftSlide", "legatoSlide", allowed] as const) {
      submit.mockClear();
      await apply(editor, kind);
      expect(submit).toHaveBeenCalledOnce();
      expect(submit.mock.lastCall?.[0].action).toEqual({
        do: "edit",
        edits: [{ do: "setTransition", from: from.note, to: to.note, kind }],
      });
      expect(tones(editor)).toMatchObject([
        { note: from.note, stop: from.stop, transitionTo: { note: to.note, kind } },
        { note: to.note, stop: to.stop, transitionFrom: { note: from.note, kind } },
      ]);
      expect(state(editor).selected).toBe(from.note);
    }
    expect((await apply(editor, allowed)).edit.kind).toBe("off");
    expect(tones(editor)[0]?.transitionTo).toBeUndefined();
    expect(tones(editor)[1]?.transitionFrom).toBeUndefined();
    await editor.perform({ do: "undo" });
    expect(tones(editor)[0]?.transitionTo?.kind).toBe(allowed);
    await editor.perform({ do: "time", by: 1 });
    expect(transitionGesture(state(editor), allowed)).toBeNull();
  },
);

test("old selections, drafts, ranges, and retired or missing anchors submit nothing", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await pair(editor);
  const request = gesture(editor, "shiftSlide");
  const score = request.basis.page.score;
  submit.mockClear();
  await editor.perform(request, score);
  await editor.perform(request, score, () => false);
  await editor.perform({ ...request, edit: { ...request.edit, to: request.edit.from } }, score, () => true);
  let placed = true;
  const retired = editor.perform(request, score, () => placed);
  placed = false;
  await retired;

  const pending = editor.perform({ do: "digit", digit: 1 });
  await editor.perform(request, score, () => true);
  await pending;
  expect(state(editor).typed).toBe("1");
  expect(transitionGesture(state(editor), "shiftSlide")).toBeNull();
  await editor.perform({ do: "cancel" });
  await editor.perform({ do: "selectAllBars" });
  expect(transitionGesture(state(editor), "shiftSlide")).toBeNull();
  await editor.perform({ do: "cancel" });

  const moved = editor.perform({ do: "time", by: 1 });
  await editor.perform(request, score, () => true);
  await moved;
  await editor.perform({ do: "edge", to: "first" });
  await editor.perform(request, state(editor).page.score, () => true);
  expect(submit).not.toHaveBeenCalled();
});

test("a delayed wrong acknowledgment is retried with the identical operation and preserves the queued selection", async () => {
  const attempts: Intent[] = [];
  const answered = deferred<void>();
  const release = deferred<void>();
  const editor = new Editor({
    ...rust,
    submit: async (intent, page) => {
      const result = await rust.submit(intent, page);
      if (intent.action.do !== "edit" || intent.action.edits[0]?.do !== "setTransition") return result;
      attempts.push(intent);
      if (attempts.length === 1) {
        answered.resolve();
        await release.promise;
        return { ...result, reply: { ...result.reply, operation: "00000000000000000000000000000001" } };
      }
      if (attempts.length === 2) {
        const bad = structuredClone(result);
        const destination = bad.page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[1];
        if (destination?.kind !== "notes" || !destination.notes[0]) throw new Error("Missing destination.");
        Reflect.deleteProperty(destination.notes[0], "transitionFrom");
        return bad;
      }
      return result;
    },
  });
  await pair(editor);
  const request = gesture(editor, "shiftSlide");
  const applying = editor.perform(request, request.basis.page.score, () => true);
  await answered.promise;
  expect(selectedNote(state(editor))?.transitionTo).toBeUndefined();
  const next = editor.perform({ do: "time", by: 1 });
  release.resolve();
  await Promise.all([applying, next]);
  expect(attempts).toHaveLength(3);
  expect(attempts.every((attempt) => attempt === attempts[0])).toBe(true);
  expect(selectedNote(state(editor))).toMatchObject({
    note: request.edit.to,
    transitionFrom: { note: request.edit.from, kind: "shiftSlide" },
  });
  await editor.perform({ do: "undo" });
  expect(tones(editor)[0]?.transitionTo).toBeUndefined();
});

test("a retry adopts a newer page without reviving the marked pair in the original receipt", async () => {
  const attempts: Intent[] = [];
  const editor = new Editor({
    ...rust,
    submit: async (intent, page) => {
      const result = await rust.submit(intent, page);
      const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
      if (edit?.do !== "setTransition") return result;
      attempts.push(intent);
      if (attempts.length === 1) {
        expect(result.reply.result).toBe("done");
        const cleared = await rust.submit(
          {
            ...intent,
            operation: "00000000000000000000000000000037",
            expected: result.page.score.revision,
            action: { do: "edit", edits: [{ ...edit, kind: "off" }] },
          },
          page,
        );
        expect(cleared.reply.result).toBe("done");
        throw new Error("Lost the first edit acknowledgment.");
      }
      return result;
    },
  });
  await pair(editor);
  const request = await apply(editor, "legatoSlide");
  expect(attempts).toHaveLength(2);
  expect(attempts[1]).toBe(attempts[0]);
  expect(state(editor).page.score.revision).toBe(String(BigInt(request.basis.page.score.revision) + 2n));
  expect(tones(editor)[0]?.transitionTo).toBeUndefined();
  expect(tones(editor)[1]?.transitionFrom).toBeUndefined();
  await editor.perform({ do: "undo" });
  expect(tones(editor)[0]?.transitionTo?.kind).toBe("legatoSlide");
});

test("voice changes reuse the checked music and edit only their already populated source lane", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({
    ...rust,
    submit,
    open: async () => {
      const blank = await rust.open("guitar", openingPage());
      const request = requestFor(blank);
      const addVoice = await rust.submit(
        {
          session: blank.score.session,
          expected: blank.score.revision,
          operation: operation(),
          action: { do: "addVoice", staff: blank.staff, voice: 2 },
        },
        request,
      );
      expect(addVoice.reply.result).toBe("done");

      let seeded = addVoice.page;
      for (const voice of [1, 2]) {
        const { measure } = seeded.score.measures[0] ?? {};
        if (!measure) throw new Error("Missing first bar.");
        const placed = await rust.submit(
          {
            session: seeded.score.session,
            expected: seeded.score.revision,
            operation: operation(),
            action: {
              do: "edit",
              edits: (voice === 1 ? [0, 3] : [3, 0]).map((fret, index) => ({
                do: "insertFret",
                at: { staff: seeded.staff, voice, measure, onset: String(index) },
                value: request.step,
                stop: { string: 1, fret },
              })),
            },
          },
          { ...request, voice },
        );
        expect(placed.reply.result).toBe("done");
        seeded = placed.page;
      }
      return seeded;
    },
  });
  await editor.open("guitar");
  const secondMark = await apply(editor, "pullOff");
  const before = state(editor);
  const retiring = gesture(editor, "pullOff");
  expect(before.page.voice).toBe(2);

  expect(await editor.selectVoice(1, before)).toBe(true);
  // The drawing gets a new identity while its checked music is reused.
  expect(state(editor).page.score.parts).toBe(before.page.score.parts);
  expect(state(editor).page.score.measures).toBe(before.page.score.measures);
  submit.mockClear();
  await editor.perform(retiring, state(editor).page.score, () => true);
  expect(submit).not.toHaveBeenCalled();
  expect(selectedNote(state(editor))).toMatchObject({
    stop: { string: 1, fret: 0 },
    transitionCandidate: { ascending: true },
  });
  const firstMark = await apply(editor, "legatoSlide");
  const active = state(editor);
  expect(await editor.selectVoice(2, active)).toBe(true);
  expect(state(editor).page.score.parts).toBe(active.page.score.parts);
  expect(selectedNote(state(editor))?.transitionTo).toEqual({ note: secondMark.edit.to, kind: "pullOff" });
  expect((await apply(editor, "pullOff")).edit.kind).toBe("off");
  expect(tones(editor)[0]?.transitionTo).toEqual({ note: firstMark.edit.to, kind: "legatoSlide" });
  expect(selectedNote(state(editor))?.transitionTo).toBeUndefined();
});

test.each(["done", "stale", "refused", "doneWindow", "doneOmittedLane"] as const)(
  "a forged %s on a same-session lane, caret or window retries the original transition",
  async (kind) => {
    const attempts: Intent[] = [];
    let secondStaff = "";
    const read = vi.fn(rust.read);
    const editor = new Editor({
      ...rust,
      read,
      submit: async (intent, request) => {
        if (intent.action.do !== "edit" || intent.action.edits[0]?.do !== "setTransition") {
          return rust.submit(intent, request);
        }
        attempts.push(intent);
        if (attempts.length !== 1) return rust.submit(intent, request);
        const result = await rust.submit(intent, request);
        const edit = intent.action.edits[0];
        const cleared = await rust.submit(
          {
            ...intent,
            operation: operation(),
            expected: result.page.score.revision,
            action: { do: "edit", edits: [{ ...edit, kind: "off" }] },
          },
          request,
        );
        expect(result.reply.result).toBe("done");
        expect(cleared.reply.result).toBe("done");
        const origin = state(editor);
        const { measure } = origin.page.score.measures[0] ?? {};
        if (!measure) throw new Error("Missing first bar.");
        const page = await rust.read(intent.session, {
          ...request,
          ...(kind === "doneWindow" ? { count: 1 } : {}),
          ...(kind === "done" || kind === "refused" || kind === "doneOmittedLane" ? { staff: secondStaff } : {}),
          caret: { measure, onset: kind === "doneWindow" || kind === "doneOmittedLane" ? "0" : "1" },
        });
        if (kind === "stale") return { page, reply: { result: "stale", current: page.score.revision } };
        if (kind === "refused") {
          return {
            page,
            reply: { result: "refused", refusal: { reason: "transitionTarget", choices: [], message: "Wrong page." } },
          };
        }
        if (kind === "doneOmittedLane") {
          const parts = page.score.parts.filter((part) => part.staves.some(({ staff }) => staff === secondStaff));
          return { page: { ...page, score: { ...page.score, parts } }, reply: result.reply };
        }
        return { page, reply: result.reply };
      },
    });
    await editor.open("guitarDuo");
    await writePair(editor);
    const origin = state(editor).page;
    const second = origin.score.parts[1]?.staves[0]?.staff;
    if (!second) throw new Error("Missing second guitar.");
    secondStaff = second;

    read.mockClear();
    const mark = await apply(editor, "shiftSlide");
    if (kind === "doneOmittedLane") {
      expect(read).toHaveBeenCalledExactlyOnceWith(
        origin.score.session,
        expect.objectContaining({ staff: origin.staff, voice: origin.voice }),
      );
    }
    expect(attempts).toHaveLength(2);
    expect(attempts[1]).toBe(attempts[0]);
    expect(state(editor).page.staff).toBe(origin.staff);
    expect(selectedNote(state(editor))?.note).toBe(mark.edit.from);
    expect(selectedNote(state(editor))?.transitionTo).toBeUndefined();
    expect(state(editor).page.score.revision).toBe(String(BigInt(origin.score.revision) + 2n));
  },
);

test("a stale envelope at the submitted revision is retried before applying any page", async () => {
  const attempts: Intent[] = [];
  const editor = new Editor({
    ...rust,
    submit: async (intent, request) => {
      if (intent.action.do === "edit" && intent.action.edits[0]?.do === "setTransition") {
        attempts.push(intent);
        if (attempts.length === 1) {
          const page = await rust.read(intent.session, request);
          return { page, reply: { result: "stale", current: intent.expected } };
        }
      }
      return rust.submit(intent, request);
    },
  });
  await pair(editor);
  await apply(editor, "hammerOn");
  expect(attempts).toHaveLength(2);
  expect(attempts[1]).toBe(attempts[0]);
  expect(selectedNote(state(editor))?.transitionTo?.kind).toBe("hammerOn");
});

test.each(["ordinary", "malformed receipt", "stale recovery", "retired"] as const)(
  "retry reconciles a deleted source track after a lost transition reply (%s)",
  async (scenario) => {
    const attempts: Intent[] = [];
    const reads: { staff: string | null; voice: number }[] = [];
    const portSubmit = vi.fn(rust.submit);
    let sourceTrack = "";
    let accepted: Submitted | undefined;
    let deleted: Page | undefined;
    let oldPage: Page | undefined;
    let returnedStale = false;
    let recoveryHeld = false;
    const releaseRecovery = deferred<void>();
    const editor = new Editor({
      ...rust,
      read: async (session, request) => {
        if (deleted) {
          reads.push({ staff: request.staff, voice: request.voice });
          if (scenario === "retired" && request.staff === null) {
            recoveryHeld = true;
            await releaseRecovery.promise;
          }
          if (scenario === "stale recovery" && request.staff === null && !returnedStale && oldPage) {
            returnedStale = true;
            return oldPage;
          }
        }
        return rust.read(session, request);
      },
      submit: async (intent, request) => {
        const result = await portSubmit(intent, request);
        if (intent.action.do !== "edit" || intent.action.edits[0]?.do !== "setTransition") return result;
        attempts.push(intent);
        if (attempts.length === 1) {
          expect(result.reply.result).toBe("done");
          accepted = result;
          oldPage = await rust.read(intent.session, { ...request, staff: null });
          const removal = await portSubmit(
            {
              ...intent,
              expected: result.page.score.revision,
              operation: operation(),
              action: { do: "deletePart", part: sourceTrack, confirmed: true },
            },
            request,
          );
          expect(removal.reply.result).toBe("done");
          deleted = removal.page;
          expect(deleted.staff).not.toBe(request.staff);
        } else {
          expect(result.reply).toEqual(accepted?.reply);
          expect(result.page).toEqual(deleted);
        }
        if (attempts.length <= 3) throw new Error("Lost transition acknowledgment.");
        if (attempts.length === 4 && scenario === "malformed receipt") {
          return { ...result, reply: { ...result.reply, operation: operation() } };
        }
        return result;
      },
    });

    await editor.open("guitarDuo");
    const opened = state(editor).page;
    const second = opened.score.parts[1];
    const staff = second?.staves[0]?.staff;
    if (!second || !staff) throw new Error("Missing second guitar.");
    sourceTrack = second.part;
    expect(await editor.selectTrack(staff, opened.score)).toBe(true);
    await writePair(editor);
    const mark = gesture(editor, "shiftSlide");
    const applying = editor.perform(mark, mark.basis.page.score, () => true);
    try {
      await vi.waitFor(() => expect(state(editor).problem?.kind).toBe("lost"));
      expect(attempts).toHaveLength(3);
      expect(reads).toHaveLength(0);
      void editor.perform({ do: "confirm" });
      if (scenario === "retired") {
        await vi.waitFor(() => expect(recoveryHeld).toBe(true));
        const replacement = editor.open("guitar");
        releaseRecovery.resolve();
        await Promise.all([replacement, applying]);
        expect(state(editor).page.score.session).not.toBe(opened.score.session);
        expect(state(editor).page.score.revision).toBe("0");
        expect(state(editor).problem).toBeNull();
        expect(attempts).toHaveLength(4);
        return;
      }
      await vi.waitFor(() => {
        expect(state(editor).page.score.revision).toBe(deleted?.score.revision);
        expect(state(editor).page.staff).toBe(opened.staff);
      });
      await applying;
      expect(state(editor).problem).toBeNull();
      expect(attempts).toHaveLength(scenario === "ordinary" ? 4 : 5);
      expect(attempts.every((intent) => intent === attempts[0])).toBe(true);
      expect(reads[0]).toEqual({ staff, voice: 1 });
      expect(reads.some((read) => read.staff === null)).toBe(true);
      expect(returnedStale).toBe(scenario === "stale recovery");

      await editor.perform({ do: "undo" });
      const restored = state(editor).page.score.parts.find((part) => part.part === sourceTrack);
      const marked = restored?.staves[0]?.bars[0]?.voices[0]?.cells[0];
      expect(marked?.kind === "notes" && marked.notes[0]?.transitionTo).toEqual({
        note: mark.edit.to,
        kind: "shiftSlide",
      });
      await editor.perform({ do: "undo" });
      const unmarked = state(editor).page.score.parts.find((part) => part.part === sourceTrack);
      const first = unmarked?.staves[0]?.bars[0]?.voices[0]?.cells[0];
      expect(first?.kind === "notes" && first.notes[0]?.transitionTo).toBeUndefined();
    } finally {
      releaseRecovery.resolve();
      if (state(editor).problem?.kind === "lost") await editor.perform({ do: "cancel" });
      await applying;
    }
  },
);

test.each(["done", "refused", "retry", "recover"] as const)(
  "a sent transition keeps its tab until %s settles, while predispatch selection may switch",
  async (outcome) => {
    const library = await mkdtemp(join(tmpdir(), "too-loud-transition-tabs-"));
    const port = startManagedRust(library);
    let hostAnswered = false;
    const finish = deferred<void>();
    let settling = false;
    const settle = deferred<void>();
    const attempts: Intent[] = [];
    let recovering = false;
    let pending: Promise<void> | undefined;
    let settlement: Promise<void> | undefined;
    let origin: Editor | undefined;
    try {
      const desk = new DocumentDesk({
        ...port,
        read: async (session, request) => {
          const page = await port.read(session, request);
          if (recovering) {
            settling = true;
            await settle.promise;
          }
          return page;
        },
        submit: async (intent, request) => {
          const edit = intent.action.do === "edit" ? intent.action.edits[0] : undefined;
          if (edit?.do !== "setTransition") return port.submit(intent, request);
          attempts.push(intent);
          const action =
            outcome === "refused" ? ({ do: "edit", edits: [{ ...edit, to: edit.from }] } as const) : intent.action;
          const answer = await port.submit({ ...intent, action }, request);
          expect(answer.reply.result).toBe(outcome === "refused" ? "refused" : "done");
          hostAnswered = true;
          await finish.promise;
          if (outcome === "retry" || outcome === "recover") {
            if (attempts.length <= 3) throw new Error("Lost transition acknowledgment.");
            settling = true;
            await settle.promise;
          }
          return answer;
        },
      });
      await desk.open("piano");
      const other = desk.state().active;
      await desk.open("guitar");
      const document = desk.state().active;
      if (!other || !document || other === document) throw new Error("Missing two score tabs.");
      origin = document.editor;
      await writePair(origin);
      const old = state(origin).page;
      const otherPage = state(other.editor).page;
      const queued = apply(origin, "hammerOn");
      expect(desk.select(other.id)).toBe(true);
      expect(desk.select(document.id)).toBe(true);
      await queued;
      expect(attempts).toHaveLength(0);

      pending = apply(origin, "hammerOn").then(() => undefined);
      await vi.waitFor(() => expect(hostAnswered).toBe(true));
      const switchedWhileSent = desk.select(other.id);
      if (switchedWhileSent) expect(desk.select(document.id)).toBe(true);
      await desk.requestClose(document.id);
      expect(desk.state().active).toBe(document);
      expect(desk.state().items).toHaveLength(2);
      finish.resolve();

      const uncertain = outcome === "retry" || outcome === "recover";
      if (uncertain) {
        const owner = origin;
        await vi.waitFor(() => expect(state(owner).problem?.kind).toBe("lost"));
        expect(desk.select(other.id)).toBe(false);
        recovering = outcome === "recover";
        settlement = origin.perform({ do: recovering ? "cancel" : "confirm" });
        await vi.waitFor(() => expect(settling).toBe(true));
        expect(desk.select(other.id)).toBe(false);
        await desk.requestClose(document.id);
        expect(desk.state().active).toBe(document);
        expect(desk.state().items).toHaveLength(2);
        settle.resolve();
      }
      await (settlement ?? pending);
      const reconciled = state(origin);
      if (outcome === "refused") {
        expect(reconciled.problem?.kind).toBe("refused");
        expect(reconciled.page.score.revision).toBe(old.score.revision);
        expect(reconciled.page.lastOperation).toBe(old.lastOperation);
        expect(selectedNote(reconciled)?.transitionTo).toBeUndefined();
      } else {
        expect(reconciled.problem).toBeNull();
        expect(reconciled.page.score.revision).toBe(String(BigInt(old.score.revision) + 1n));
        expect(reconciled.page.lastOperation).toBe(attempts[0]?.operation);
        expect(selectedNote(reconciled)?.transitionTo?.kind).toBe("hammerOn");
      }
      expect(switchedWhileSent).toBe(false);
      expect(attempts).toHaveLength(outcome === "retry" ? 4 : outcome === "recover" ? 3 : 1);
      expect(attempts.every((intent) => intent === attempts[0])).toBe(true);
      expect(origin.documentCloseBlock()).toBeNull();
      expect(desk.select(other.id)).toBe(true);
      expect(state(other.editor).page).toBe(otherPage);
      expect(desk.select(document.id)).toBe(true);
      expect(state(origin).page).toBe(reconciled.page);
      if (outcome !== "refused") {
        await origin.perform({ do: "undo" });
        expect(tones(origin)[0]?.transitionTo).toBeUndefined();
        expect(tones(origin)).toHaveLength(2);
        await origin.perform({ do: "redo" });
        expect(tones(origin)[0]?.transitionTo?.kind).toBe("hammerOn");
      }
    } finally {
      finish.resolve();
      settle.resolve();
      await pending;
      await settlement;
      if (origin && state(origin).problem?.kind === "lost") await origin.perform({ do: "cancel" });
      port.end();
      await port.exited;
      await rm(library, { force: true, recursive: true });
    }
  },
);
