import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { currentCell, currentStop, Editor, type Gesture, selectedNote, techniqueEdit } from "../src/editor/editor.ts";
import { CallError, connect } from "../src/session/port.ts";
import type { Intent, Page, PageRequest, SessionPort, Submitted } from "../src/session/protocol.ts";
import { DocumentDesk } from "../src/workspace/DocumentDesk.ts";
import { deferred, operation, startManagedRust, state, structure } from "./guitar-test.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;

beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

/** Passes every call to Rust and lets a test hold back or lose an answer. */
function port(submit: (intent: Intent, page: PageRequest) => Promise<Submitted>): SessionPort {
  return { open: rust.open, read: rust.read, submit };
}

const notes = (editor: Editor) =>
  editor
    .state()
    ?.page.score.parts[0]?.staves[0]?.bars.flatMap(({ voices }) => voices[0]?.cells ?? [])
    .flatMap((cell) =>
      cell.kind === "notes" ? cell.notes.map(({ stop }) => `${cell.onset}: ${stop?.string}/${stop?.fret}`) : [],
    );

test("a lost answer is asked for again with the same number, and the note is there once", async () => {
  const sent: Intent[] = [];
  const editor = new Editor(
    port(async (intent, page) => {
      sent.push(structuredClone(intent));
      const answer = await rust.submit(intent, page);
      if (sent.length === 1) throw new Error("the line went dead after Rust had answered");
      return answer;
    }),
  );
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 0 });
  expect(sent).toHaveLength(2);
  expect(sent[1]).toEqual(sent[0]);
  expect(notes(editor)).toEqual(["0: 1/0"]);
  expect(editor.state()?.page.score.revision).toBe("1");

  // A new wish of the musician gets a new number.
  await editor.perform({ do: "digit", digit: 5 });
  expect(sent[2]?.operation).not.toBe(sent[0]?.operation);
});

test("when no answer comes at all, Enter sends the same request and nothing is entered twice", async () => {
  let dead = true;
  const sent: Intent[] = [];
  const editor = new Editor(
    port(async (intent, page) => {
      sent.push(intent);
      const answer = await rust.submit(intent, page);
      if (dead) throw new Error("no answer");
      return answer;
    }),
  );
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 0 });
  expect(editor.state()?.problem?.kind).toBe("lost");
  dead = false;
  await editor.perform({ do: "confirm" });
  expect(new Set(sent.map(({ operation }) => operation)).size).toBe(1);
  expect(editor.state()?.problem).toBeNull();
  expect(notes(editor)).toEqual(["0: 1/0"]);
  expect(editor.state()?.page.score.revision).toBe("1");
});

/** An editor whose line to Rust can be cut before anything arrives. */
async function cuttable() {
  const line = { isDead: false };
  const pass = <A extends unknown[], T>(call: (...given: A) => Promise<T>) => {
    return (...given: A): Promise<T> => (line.isDead ? Promise.reject(new Error("cut")) : call(...given));
  };
  const editor = new Editor({ open: pass(rust.open), read: pass(rust.read), submit: pass(rust.submit) });
  await editor.open("guitar");
  const type = async (...gestures: Gesture[]) => {
    for (const gesture of gestures) void editor.perform(gesture);
    await editor.idle();
  };
  return { line, editor, type };
}

const digit = (digit: number): Gesture => ({ do: "digit", digit });
const right: Gesture = { do: "time", by: 1 };

test("while no answer comes, nothing that was typed is lost, and only a later key answers the question", async () => {
  const { line, editor, type } = await cuttable();
  line.isDead = true;
  // This Enter was typed before anyone could see the question.
  await type(digit(0), right, digit(7), { do: "confirm" });
  expect(editor.state()?.problem?.kind).toBe("lost");
  expect(notes(editor)).toEqual([]);
  await type(right, digit(5));
  expect(editor.state()?.problem?.kind).toBe("lost");
  // The line is still dead, so Enter leads to the same question.
  await type({ do: "confirm" });
  expect(editor.state()?.problem?.kind).toBe("lost");
  line.isDead = false;
  await type({ do: "confirm" });
  expect(notes(editor)).toEqual(["0: 1/0", "1: 1/7", "2: 1/5"]);
  expect(editor.state()?.problem).toBeNull();
});

test("Escape gives up the lost action alone", async () => {
  const { line, editor, type } = await cuttable();
  line.isDead = true;
  await type(digit(0), right, digit(7));
  line.isDead = false;
  await type({ do: "cancel" });
  expect(notes(editor)).toEqual(["1: 1/7"]);
});

test("a move that gets no answer can be repeated, and no key after it lands in the wrong bar", async () => {
  const { line, editor, type } = await cuttable();
  await editor.open("longGuitar");
  const bar = () => editor.state()?.page.stops[editor.state()?.caret ?? 0]?.number;
  const revision = editor.state()?.page.score.revision;
  line.isDead = true;
  await type({ do: "goto", bar: 200 }, digit(9));
  expect(editor.state()?.problem?.kind).toBe("lost");
  line.isDead = false;
  await type({ do: "cancel" });
  expect([bar(), editor.state()?.page.score.revision]).toEqual([1, revision]);
  line.isDead = true;
  await type({ do: "goto", bar: 200 }, digit(9));
  line.isDead = false;
  await type({ do: "confirm" });
  expect(bar()).toBe(200);
  expect(editor.state()?.page.score.revision).not.toBe(revision);
});

test("a score that did not open can be asked for again, or another one instead", async () => {
  const { line, editor, type } = await cuttable();
  line.isDead = true;
  const opened = editor.open("piano");
  await editor.idle();
  expect(editor.state()?.problem?.kind).toBe("lost");
  line.isDead = false;
  await type({ do: "confirm" });
  await opened;
  expect(editor.state()?.page.score.parts[0]?.staves).toHaveLength(2);

  line.isDead = true;
  await type({ do: "undo" }, digit(3));
  line.isDead = false;
  await editor.open("guitar");
  expect(editor.state()).toMatchObject({ problem: null, view: "tab" });
  expect(notes(editor)).toEqual([]);
});

test("keys for a score that did not open do not reach the old one", async () => {
  const { line, editor, type } = await cuttable();
  line.isDead = true;
  void editor.open("longGuitar");
  await type(right, digit(7));
  line.isDead = false;
  await type({ do: "cancel" });
  expect(notes(editor)).toEqual([]);
});

test("an action that is given up although it arrived is shown", async () => {
  let isDeaf = true;
  const editor = new Editor(
    port(async (intent, page) => {
      const answer = await rust.submit(intent, page);
      if (isDeaf) throw new Error("the answer is lost");
      return answer;
    }),
  );
  await editor.open("guitar");
  await editor.perform(digit(0));
  void editor.perform(right);
  void editor.perform(digit(7));
  isDeaf = false;
  await editor.perform({ do: "cancel" });
  await editor.idle();
  expect(editor.state()?.problem).toBeNull();
  expect(notes(editor)).toEqual(["0: 1/0", "1: 1/7"]);
});

test("an undo that waited takes back the action that had arrived after all", async () => {
  let isDeaf = true;
  const editor = new Editor(
    port(async (intent, page) => {
      const answer = await rust.submit(intent, page);
      if (isDeaf) throw new Error("the answer is lost");
      return answer;
    }),
  );
  await editor.open("guitar");
  void editor.perform(digit(0));
  void editor.perform(right);
  await editor.perform({ do: "undo" });
  expect(editor.state()).toMatchObject({ problem: { kind: "lost" }, waiting: 2 });
  isDeaf = false;
  await editor.perform({ do: "cancel" });
  await editor.idle();
  expect(notes(editor)).toEqual([]);
  expect(editor.state()?.page.score.revision).toBe("2");
});

test("a new score does not wait for the keys that were typed for the old one", async () => {
  const sent = new Set<string>();
  let cut = () => {};
  const isCut = new Promise<void>((resolve) => (cut = resolve));
  const editor = new Editor(
    port(async ({ operation }) => {
      sent.add(operation);
      await isCut;
      throw new Error("cut");
    }),
  );
  await editor.open("guitar");
  void editor.perform(digit(3));
  void editor.perform(digit(4));
  await vi.waitFor(() => expect(sent.size).toBe(1));
  const opened = editor.open("piano");
  cut();
  await opened;
  expect(sent.size).toBe(1);
  expect(editor.state()).toMatchObject({ view: "staff", problem: null });
});

test("a call that Rust turns down is not repeated", async () => {
  let calls = 0;
  const editor = new Editor(
    port((intent, page) => {
      calls += 1;
      return rust.submit(intent, page);
    }),
  );
  await editor.open("guitar");
  const { page } = editor.state() ?? {};
  if (!page) throw new Error("no score is open");
  const request = { first: 1, count: 8, step: { base: "quarter", dots: 0, tuplet: null }, voice: 1 } as const;
  await rust.open("guitar", { ...request, staff: null, caret: null });
  await editor.perform(digit(3));
  expect(calls).toBe(1);
  expect(editor.state()?.problem).toEqual({
    kind: "refused",
    message: "This score is no longer open. Open it again.",
  });
});

test("keys typed during a slow answer wait for it and then act on its result", async () => {
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  const sent: Intent[] = [];
  const editor = new Editor(
    port(async (intent, page) => {
      sent.push(intent);
      const answer = await rust.submit(intent, page);
      if (sent.length === 1) await held;
      return answer;
    }),
  );
  await editor.open("guitar");
  const typed = [
    editor.perform({ do: "digit", digit: 0 }),
    editor.perform({ do: "string", by: 1 }),
    editor.perform({ do: "time", by: 1 }),
    editor.perform({ do: "digit", digit: 7 }),
  ];
  await Promise.resolve();
  release();
  await Promise.all(typed);
  // The same pitch moved to string 2, then a new note on that string.
  expect(notes(editor)).toEqual(["0: 2/5", "1: 2/7"]);
  expect(sent.map(({ expected }) => expected)).toEqual(["0", "1", "2"]);
});

test("an old receipt after undo brings nothing back", async () => {
  const editor = new Editor(port(rust.submit));
  const sent: [Intent, PageRequest][] = [];
  const watching = new Editor(
    port((intent, page) => {
      sent.push([intent, page]);
      return rust.submit(intent, page);
    }),
  );
  await watching.open("guitar");
  await watching.perform({ do: "digit", digit: 0 });
  await watching.perform({ do: "undo" });
  const [first] = sent;
  if (!first) throw new Error("nothing was sent");
  const replay = await rust.submit(...first);
  expect(replay.reply).toMatchObject({ result: "done", revision: "1", change: { kind: "edited" } });
  // The page is the score of now, not of the receipt.
  expect(replay.page.score.revision).toBe("2");
  expect(notes(watching)).toEqual([]);
  expect(editor.state()).toBeNull();
});

test("an answer with an older score never replaces the newer one, even beyond the numbers of JavaScript", async () => {
  // These two are the same number for JavaScript.
  const [older, newer] = ["9007199254740992", "9007199254740993"];
  expect(Number(older)).toBe(Number(newer));
  let revision = newer;
  const numbered = async (page: Promise<Page>): Promise<Page> => {
    const known = await page;
    return { ...known, score: { ...known.score, revision } };
  };
  const editor = new Editor({
    ...rust,
    open: (score, page) => numbered(rust.open(score, page)),
    read: (session, page) => numbered(rust.read(session, page)),
  });
  await editor.open("longGuitar");
  revision = older;
  await editor.perform({ do: "goto", bar: 200 });
  expect(editor.state()?.page.score).toMatchObject({
    revision: newer,
    measures: [{ number: 1 }, ...Array(15).fill({})],
  });
  revision = newer;
  await editor.perform({ do: "goto", bar: 200 });
  expect(editor.state()?.page.stops[editor.state()?.caret ?? 0]).toMatchObject({ number: 200 });
});

test("a change by somebody else is shown first, and the musician decides about the own one", async () => {
  const editor = new Editor(port(rust.submit));
  await editor.open("guitar");
  const state = editor.state();
  if (!state) throw new Error("no score is open");
  const { score, staff, stops } = state.page;
  const measure = stops[0]?.measure ?? "";
  const quarter = { base: "quarter", dots: 0, tuplet: null } as const;
  await rust.submit(
    {
      session: score.session,
      expected: "0",
      operation: "f".repeat(32),
      action: {
        do: "edit",
        edits: [
          {
            do: "insertFret",
            at: { staff, voice: 1, measure, onset: "2" },
            value: quarter,
            stop: { string: 6, fret: 3 },
          },
        ],
      },
    },
    { first: 1, count: 8, step: quarter, staff, voice: 1, caret: null },
  );

  await editor.perform({ do: "digit", digit: 0 });
  expect(editor.state()?.problem?.kind).toBe("stale");
  expect(notes(editor)).toEqual(["2: 6/3"]);
  expect(currentStop(editor.state() ?? state)).toMatchObject({ onset: "0" });

  await editor.perform({ do: "confirm" });
  expect(editor.state()?.problem).toBeNull();
  expect(notes(editor)).toEqual(["0: 1/0", "2: 6/3"]);
});

test("a silent note delivery waits for a decision, then checks the exact committed note", async () => {
  const submitted: [Intent, PageRequest][] = [];
  const first = deferred<Submitted>();
  const written = deferred<Submitted>();
  const editor = new Editor(
    port(async (intent, request) => {
      submitted.push([structuredClone(intent), structuredClone(request)]);
      if (submitted.length === 1) {
        written.resolve(await rust.submit(intent, request));
        return first.promise;
      }
      return new Promise<Submitted>(() => {});
    }),
  );
  await editor.open("guitar");
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    void editor.perform(digit(3));
    const committed = await written.promise;
    await vi.advanceTimersByTimeAsync(15_000);
    expect(editor.state()?.problem?.kind).toBe("lost");
    expect(submitted).toHaveLength(3);
    expect(submitted.every((request) => JSON.stringify(request) === JSON.stringify(submitted[0]))).toBe(true);
    expect(committed.page.score.revision).toBe("1");
    first.resolve(committed);
    await vi.advanceTimersByTimeAsync(0);
    await editor.perform({ do: "confirm" });
    expect(submitted).toHaveLength(3);
    expect(notes(editor)).toEqual(["0: 1/3"]);
    expect(editor.state()?.page.score.revision).toBe("1");
  } finally {
    vi.useRealTimers();
  }
});

test("a stale replay cannot offer a fresh action while the older send is pending", async () => {
  const submitted: Intent[] = [];
  const first = deferred<Submitted>();
  const otherEdit = deferred<void>();
  const editor = new Editor(
    port(async (intent, request) => {
      submitted.push(structuredClone(intent));
      if (submitted.length === 1) {
        expect(intent.action.do).toBe("edit");
        // Advance the actual score while holding this delivery before it reaches Rust.
        await rust.submit({ ...intent, operation: "aa".repeat(16) }, request);
        otherEdit.resolve();
        return first.promise;
      }
      return rust.submit(intent, request);
    }),
  );
  await editor.open("guitar");
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    void editor.perform(digit(3));
    await otherEdit.promise;
    await vi.advanceTimersByTimeAsync(5000);
    await editor.idle();
    expect(editor.state()?.problem?.kind).toBe("lost");
    expect(submitted).toHaveLength(2);
    expect(submitted[1]).toEqual(submitted[0]);
    expect(editor.documentCloseBlock()).toMatch(/decision/i);
    await editor.perform({ do: "cancel" });
    expect(submitted).toHaveLength(2);
    expect(editor.state()?.page.score.revision).toBe("1");
    expect(notes(editor)).toEqual(["0: 1/3"]);
  } finally {
    vi.useRealTimers();
  }
});

test("a silent caret read can be retired and never applies its late placement", async () => {
  const first = deferred<Page>();
  const pageReady = deferred<Page>();
  let hold = false;
  const editor = new Editor({
    ...rust,
    read: async (session, request) => {
      if (!hold) return rust.read(session, request);
      if (request.first > 1) {
        void rust.read(session, request).then(pageReady.resolve, pageReady.reject);
      }
      return first.promise;
    },
  });
  await editor.open("longGuitar");
  const bar = () => editor.state()?.page.stops[editor.state()?.caret ?? 0]?.number;
  const original = notes(editor);
  const revision = editor.state()?.page.score.revision;
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    hold = true;
    void editor.perform({ do: "goto", bar: 200 });
    void editor.perform(digit(9));
    const late = await pageReady.promise;
    await vi.advanceTimersByTimeAsync(15_000);
    expect(editor.state()?.problem?.kind).toBe("lost");
    await editor.perform({ do: "cancel" });
    expect(bar()).toBe(1);
    expect(notes(editor)).toEqual(original);
    expect(editor.state()?.page.score.revision).toBe(revision);
    hold = false;
    await editor.perform({ do: "goto", bar: 10 });
    first.resolve(late);
    await editor.idle();
    expect(bar()).toBe(10);
    expect(editor.state()?.page.score.revision).toBe(revision);
  } finally {
    vi.useRealTimers();
  }
});

test.each([
  "requested first",
  "neighboring bar",
  "last instead of first",
  "requested last",
  "first instead of last",
  "rewritten known measure",
  "absent managed ID",
  "different managed ID",
  "genuine scratch",
  "project ID on scratch",
  "newer revision",
  "shorter tail",
] as const)("a queued fret follows only a compatible numbered caret read: %s", async (scenario) => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-caret-owner-"));
  const writer = startManagedRust(library);
  const started = deferred<{ session: string; request: PageRequest }>();
  const held = deferred<Page>();
  const writes: { intent: Intent; stop: ReturnType<typeof currentStop> }[] = [];
  let reading = false;
  const desk = new DocumentDesk({
    ...writer,
    read: (session, request) => {
      if (!reading) return writer.read(session, request);
      started.resolve({ session, request });
      return held.promise;
    },
    submit: (intent, request) => {
      const active = desk.state().active?.editor;
      if (active) writes.push({ intent, stop: currentStop(state(active)) });
      return writer.submit(intent, request);
    },
  });
  try {
    await desk.open("longGuitar");
    const active = desk.state().active;
    if (!active) throw new Error("Missing document.");
    const { editor, id } = active;
    const scratch = scenario === "genuine scratch" || scenario === "project ID on scratch";
    if (!scratch) await desk.save(id);
    const left = ["requested last", "first instead of last", "rewritten known measure"].includes(scenario);
    if (left) {
      await editor.perform({ do: "goto", bar: 200 });
      const [first] = state(editor).page.score.measures;
      if (!first) throw new Error("Missing window start.");
      await editor.perform({ do: "goto", bar: first.number });
      expect(state(editor).caret).toBe(0);
    }
    const before = state(editor).page;
    const previous = currentStop(state(editor));
    const number = scenario === "shorter tail" ? before.score.measureCount : 200;
    reading = true;
    const moving = editor.perform(left ? { do: "time", by: -1 } : { do: "goto", bar: number });
    const { session, request } = await started.promise;
    const target = request.caret;
    if (!target || !("number" in target)) throw new Error("Expected a numbered caret request.");
    expect(target).toEqual({ number: left ? previous.number - 1 : number, onset: left ? "last" : "first" });

    if (scenario === "newer revision" || scenario === "shorter tail") {
      const basis = await writer.read(
        session,
        scenario === "shorter tail"
          ? request
          : {
              ...request,
              first: 1,
              caret: { number: 1, onset: "first" },
            },
      );
      const stop = basis.stops[basis.caret];
      if (!stop) throw new Error("Missing Rust caret.");
      const point = { measure: stop.measure, number: stop.number };
      const openingCell = basis.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells.find(
        ({ kind }) => kind === "notes",
      );
      const note = openingCell?.kind === "notes" ? openingCell.notes[0] : undefined;
      if (scenario === "newer revision" && !note?.stop) throw new Error("Missing independent fretted note.");
      const action: Intent["action"] =
        note?.stop && scenario === "newer revision"
          ? {
              do: "edit",
              edits: [
                {
                  do: "changeFret",
                  note: note.note,
                  stop: { string: note.stop.string, fret: note.stop.fret === 7 ? 8 : 7 },
                },
              ],
            }
          : { do: "bars", command: "delete", from: point, to: point };
      const changed = await writer.submit(
        { session, expected: basis.score.revision, operation: operation(), action },
        request,
      );
      expect(changed.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    }
    const valid = await writer.read(session, request);
    let reply = valid;
    if (
      scenario === "neighboring bar" ||
      scenario === "last instead of first" ||
      scenario === "first instead of last"
    ) {
      const caret = {
        number: scenario === "neighboring bar" ? target.number - 1 : target.number,
        onset: scenario === "neighboring bar" ? target.onset : target.onset === "last" ? "first" : "last",
      } as const;
      reply = await writer.read(session, { ...request, caret });
      expect(reply.score.measures).toEqual(valid.score.measures);
      expect(reply.stops[reply.caret]).not.toEqual(valid.stops[valid.caret]);
    } else if (scenario === "absent managed ID") {
      reply = structuredClone(valid);
      Reflect.deleteProperty(reply, "project");
    } else if (scenario === "different managed ID" || scenario === "project ID on scratch") {
      reply = { ...valid, project: { id: "99", dirty: false } };
    } else if (scenario === "rewritten known measure") {
      const known = before.score.measures.find(({ measure }) =>
        valid.score.measures.some((bar) => bar.measure === measure),
      );
      if (!known) throw new Error("Expected a measure already known to the editor.");
      const rename = <T extends { measure: string }>(bar: T): T =>
        bar.measure === known.measure ? { ...bar, measure: "other-measure" } : bar;
      reply = {
        ...valid,
        stops: valid.stops.map(rename),
        score: {
          ...valid.score,
          measures: valid.score.measures.map(rename),
          parts: valid.score.parts.map((part) => ({
            ...part,
            staves: part.staves.map((staff) => ({ ...staff, bars: staff.bars.map(rename) })),
          })),
        },
      };
    }
    const queued = editor.perform(digit(9));
    held.resolve(reply);
    await Promise.all([moving, queued]);
    const validStop = valid.stops[valid.caret];
    if (!validStop) throw new Error("Missing valid Rust stop.");
    expect(validStop.number).toBe(scenario === "shorter tail" ? target.number - 1 : target.number);
    expect(validStop.onset).toBe(left ? "3" : "0");
    if (reply !== valid) {
      expect(writes).toEqual([]);
      expect(state(editor).page).toBe(before);
      expect(currentStop(state(editor))).toEqual(previous);
      expect((await writer.read(session, request)).score.revision).toBe(before.score.revision);
      reading = false;
      await editor.perform(left ? { do: "time", by: -1 } : { do: "goto", bar: number });
      expect(currentStop(state(editor))).toEqual(validStop);
      expect(writes).toEqual([]);
    } else {
      expect(writes).toEqual([
        { intent: expect.objectContaining({ expected: valid.score.revision }), stop: validStop },
      ]);
      expect(selectedNote(state(editor))?.stop?.fret).toBe(9);
      expect(state(editor).page.lastOperation).toBe(writes[0]?.intent.operation);
    }
    expect(state(editor).page.project?.id).toBe(before.project?.id);
    expect(editor.documentCloseBlock()).toBeNull();
  } finally {
    if (reading) held.reject(new Error("Fixture retired."));
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true, force: true });
  }
});

test.each([
  "exact gap",
  "changed grid",
  "different gap onset",
  "malformed cell onset",
  "newer event",
  "deleted named measure",
] as const)("a duration change checks its named caret against the Rust projection: %s", async (scenario) => {
  const started = deferred<{ session: string; request: PageRequest }>();
  const held = deferred<Page>();
  const submit = vi.fn(rust.submit);
  const editor = new Editor({
    ...rust,
    read: (session, request) => {
      started.resolve({ session, request });
      return held.promise;
    },
    submit,
  });
  await editor.open("guitar");
  if (scenario === "deleted named measure") await editor.perform({ do: "goto", bar: 2 });
  await editor.perform(right);
  const before = state(editor).page;
  const original = currentStop(state(editor));
  expect(original).toMatchObject({ onset: "1", event: null });
  const duration = editor.perform({ do: "base", base: "half" });
  const { session, request } = await started.promise;
  expect(request.caret).toEqual({ measure: original.measure, onset: "1" });
  expect(request.step.base).toBe("half");
  if (scenario === "newer event") {
    const answer = await rust.submit(
      {
        session,
        expected: before.score.revision,
        operation: operation(),
        action: {
          do: "edit",
          edits: [
            {
              do: "insertFret",
              at: { staff: before.staff, voice: before.voice, measure: original.measure, onset: "0" },
              stop: { string: 6, fret: 3 },
              value: request.step,
            },
          ],
        },
      },
      request,
    );
    expect(answer.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
  } else if (scenario === "deleted named measure") {
    const point = { measure: original.measure, number: original.number };
    const answer = await rust.submit(
      {
        session,
        expected: before.score.revision,
        operation: operation(),
        action: { do: "bars", command: "delete", from: point, to: point },
      },
      request,
    );
    expect(answer.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
  }
  const valid = await rust.read(session, request);
  let reply =
    scenario === "changed grid"
      ? await rust.read(session, { ...request, step: { ...request.step, base: "quarter" } })
      : scenario === "different gap onset"
        ? await rust.read(session, { ...request, caret: { measure: original.measure, onset: "2" } })
        : valid;
  if (scenario === "malformed cell onset") {
    reply = structuredClone(valid);
    const cell = reply.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
    if (!cell) throw new Error("Missing projected cell.");
    Object.defineProperty(cell, "onset", { value: "malformed" });
  }
  const queued = editor.perform(digit(9));
  held.resolve(reply);
  await Promise.all([duration, queued]);
  if (scenario === "deleted named measure") {
    expect(reply.score.revision).toBe("1");
    expect(reply.stops[reply.caret]).toMatchObject({ number: original.number, onset: "0" });
    expect(reply.stops[reply.caret]?.measure).not.toBe(original.measure);
  }
  if (reply !== valid || scenario === "deleted named measure") {
    expect(submit).not.toHaveBeenCalled();
    expect(state(editor).page).toBe(before);
    expect(currentStop(state(editor))).toEqual(original);
  } else {
    const expected = scenario === "newer event" ? "0" : "1";
    expect(valid.stops[valid.caret]).toMatchObject({ onset: expected });
    expect(submit).toHaveBeenCalledOnce();
    expect(submit.mock.calls[0]?.[0].expected).toBe(valid.score.revision);
    expect(currentStop(state(editor)).onset).toBe(expected);
    expect(selectedNote(state(editor))?.stop?.fret).toBe(9);
  }
});

test.each(["timeout", "wrong operation"] as const)(
  "a queued legacy Open proceeds without retrying an in-flight score edit after %s",
  async (failure) => {
    const receipt = deferred<Submitted>();
    const held = deferred<Submitted>();
    const submit = vi.fn(async (intent: Intent, request: PageRequest) => {
      receipt.resolve(await rust.submit(intent, request));
      return held.promise;
    });
    const read = vi.fn(rust.read);
    const open = vi.fn(rust.open);
    const editor = new Editor({ ...rust, submit, read, open });
    await editor.open("guitar");
    const before = state(editor).page;
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const edit = editor.perform(digit(3));
      const committed = await receipt.promise;
      expect(committed.reply.result).toBe("done");
      if (committed.reply.result !== "done") throw new Error("Missing genuine receipt.");
      const replacement = editor.open("piano");
      if (failure === "wrong operation")
        held.resolve({ ...committed, reply: { ...committed.reply, operation: operation() } });
      await vi.advanceTimersByTimeAsync(5000);
      await Promise.all([edit, replacement]);
      const after = state(editor).page;
      expect(state(editor).score).toBe("piano");
      expect(after.score.session).not.toBe(before.score.session);
      held.resolve(committed);
      await vi.advanceTimersByTimeAsync(0);
      expect(state(editor).page).toBe(after);
      expect(state(editor).problem).toBeNull();
      expect(open).toHaveBeenCalledTimes(2);
      expect(submit).toHaveBeenCalledOnce();
      expect(read).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  },
);

test.each([
  ["duration", "refused"],
  ["duration", "opened"],
  ["duration", "no Open"],
  ["draft then page edge", "refused"],
  ["draft then Go to", "refused"],
  ["draft then page edge", "no Open"],
] as const)("an acknowledged %s keeps its continuation tied to the active score with %s", async (gesture, outcome) => {
  const committed = deferred<Submitted>();
  const receipt = deferred<Submitted>();
  const reading = deferred<Page>();
  const opened = deferred<Page>();
  const dispatched = deferred<"read" | "open">();
  const reads: [string, PageRequest][] = [];
  const writes: [Intent, PageRequest][] = [];
  const half = { base: "half", dots: 0, tuplet: null } as const;
  let armed = false;
  const editor = new Editor({
    ...rust,
    open: (score, request) => {
      if (score === "piano") {
        dispatched.resolve("open");
        if (outcome === "refused")
          return Promise.reject(new CallError("fixture", "The replacement score is unavailable."));
        return rust.open(score, request).then((page) => {
          opened.resolve(page);
          return page;
        });
      }
      return rust.open(score, request);
    },
    submit: async (intent, request) => {
      const answer = await rust.submit(intent, request);
      if (!armed) return answer;
      writes.push([intent, request]);
      committed.resolve(answer);
      return receipt.promise;
    },
    read: (session, request) => {
      if (!armed) return rust.read(session, request);
      reads.push([session, request]);
      dispatched.resolve("read");
      return reading.promise;
    },
  });
  await editor.open(gesture === "duration" ? "guitar" : "longGuitar");
  if (gesture === "duration") await editor.perform(digit(3));
  else {
    if (gesture === "draft then page edge") {
      const end = state(editor).page.score.measures.at(-1);
      if (!end) throw new Error("Missing last visible bar.");
      await editor.perform({ do: "goto", bar: end.number });
      await editor.perform({ do: "edge", to: "last" });
    }
    await editor.perform(digit(1));
    expect(state(editor).typed).toBe("1");
  }
  const before = state(editor);
  const oldCaret = currentStop(before);
  const oldCell = currentCell(before);
  const next: Gesture =
    gesture === "duration"
      ? { do: "base", base: "half" }
      : gesture === "draft then Go to"
        ? { do: "goto", bar: 200 }
        : right;
  armed = true;
  try {
    const changing = editor.perform(next);
    const answer = await committed.promise;
    const [original] = writes;
    if (!original) throw new Error("Missing acknowledged write.");
    const [intent, request] = original;
    expect(intent).toMatchObject({ session: before.page.score.session, expected: before.page.score.revision });
    expect(request.step).toEqual(before.step);
    expect(answer.reply).toMatchObject({ result: "done", change: { kind: "edited" }, operation: intent.operation });
    if (gesture === "duration") {
      expect(intent.action).toEqual({
        do: "edit",
        edits: [{ do: "changeDuration", event: oldCaret.event, value: half }],
      });
    }
    const opening = outcome === "no Open" ? null : editor.open("piano").catch((error: unknown) => error);
    receipt.resolve(answer);
    const first = await dispatched.promise;
    const [oldRead] = reads;
    if (oldRead) reading.resolve(await rust.read(...oldRead));
    await changing;
    const result = await opening;
    expect(first).toBe(outcome === "no Open" ? "read" : "open");
    expect(reads).toHaveLength(outcome === "no Open" ? 1 : 0);
    expect(writes).toEqual([original]);
    const after = state(editor);
    if (outcome === "opened") {
      expect(result).toBeUndefined();
      expect(after).toMatchObject({ score: "piano", step: before.step, problem: null });
      expect(after.page.score.session).not.toBe(before.page.score.session);
      expect(after.page).toEqual(await opened.promise);
      return;
    }
    expect(after.page).toMatchObject({
      score: { session: intent.session, revision: answer.page.score.revision },
      lastOperation: intent.operation,
      canUndo: true,
      canRedo: false,
    });
    if (outcome === "no Open") {
      expect(after.problem).toBeNull();
      expect(after.step).toEqual(gesture === "duration" ? half : before.step);
      expect(currentStop(after).number).toBe(gesture === "duration" ? oldCaret.number : oldCaret.number + 1);
      return;
    }
    expect(result).toMatchObject({ message: "The replacement score is unavailable." });
    expect(after.page.stops).toEqual(answer.page.stops);
    expect(after.step).toEqual(before.step);
    expect(currentStop(after)).toMatchObject({ measure: oldCaret.measure, onset: oldCaret.onset });
    if (gesture === "duration") {
      expect(currentCell(after)).toMatchObject({ kind: "notes", event: oldCaret.event, value: half });
      armed = false;
      await editor.perform({ do: "undo" });
      expect(currentCell(state(editor))).toEqual(oldCell);
    } else {
      expect(selectedNote(after)?.stop?.fret).toBe(1);
    }
  } finally {
    if (reads.length) reading.reject(new Error("Fixture retired."));
  }
});

test.each([
  "resolution",
  "rejection",
  "resolution and queued input",
  "resolution followed by typed unavailability",
  "resolution of an earlier ordinary caret read",
] as const)("a late Read %s frees one Escape check without deciding the original write", async (settlement) => {
  const submission = deferred<Submitted>();
  const retry = deferred<Submitted>();
  const unavailable = settlement === "resolution followed by typed unavailability";
  const resumeInput = settlement === "resolution and queued input";
  const mixed = settlement === "resolution of an earlier ordinary caret read";
  const reads: { session: string; request: PageRequest; delivery: ReturnType<typeof deferred<Page>> }[] = [];
  let attempts = 0;
  const submit = vi.fn((intent: Intent, request: PageRequest) => {
    if (++attempts === 1) return submission.promise;
    if (attempts === 2 && unavailable) return retry.promise;
    if (attempts > 3 && resumeInput) return rust.submit(intent, request);
    return Promise.reject(new Error("unanswered replay"));
  });
  const editor = new Editor({
    ...rust,
    submit,
    read: (session, request) => {
      const delivery = deferred<Page>();
      reads.push({ session, request, delivery });
      return delivery.promise;
    },
  });
  await editor.open("guitar");
  const before = state(editor).page;
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    if (mixed) {
      const placing = editor.perform({ do: "base", base: "half" });
      await vi.advanceTimersByTimeAsync(15_000);
      await placing;
      expect(state(editor).problem?.kind).toBe("lost");
      expect(reads).toHaveLength(3);
      await editor.perform({ do: "cancel" });
      expect(state(editor).problem).toBeNull();
    }
    void editor.perform(digit(3));
    await vi.advanceTimersByTimeAsync(unavailable ? 10_000 : 5000);
    expect(state(editor).problem?.kind).toBe("lost");
    const [original] = submit.mock.calls;
    if (!original) throw new Error("Missing original write.");
    expect(submit.mock.calls).toEqual([original, original, original]);
    const checkWithEscape = async () => {
      const checking = editor.perform({ do: "cancel" });
      await vi.advanceTimersByTimeAsync(5000);
      await checking;
      expect(state(editor).problem?.kind).toBe("lost");
      expect(state(editor).page).toBe(before);
      expect(editor.documentCloseBlock()).toMatch(/decision/i);
      expect(submit).toHaveBeenCalledTimes(3);
    };
    for (let attempt = 0; attempt < 5; attempt++) await checkWithEscape();
    expect(reads).toHaveLength(4);
    const [expired] = reads;
    if (!expired) throw new Error("Missing expired check.");
    if (settlement === "rejection") expired.delivery.reject(new Error("late rejection"));
    else expired.delivery.resolve(await rust.read(expired.session, expired.request));
    await vi.advanceTimersByTimeAsync(0);
    expect(state(editor).page).toBe(before);
    await checkWithEscape();
    expect(reads).toHaveLength(5);
    expect(reads.every(({ request }) => JSON.stringify(request) === JSON.stringify(expired.request))).toBe(true);
    await checkWithEscape();
    expect(reads).toHaveLength(5);
    await editor.bars("clear");
    expect(state(editor).barNotice).toMatch(/current score question/);
    expect(submit).toHaveBeenCalledTimes(3);
    if (unavailable) {
      retry.reject(new CallError("sessionUnavailable", "The host could not check this delivery."));
      await vi.advanceTimersByTimeAsync(0);
    }
    if (unavailable || resumeInput) {
      await editor.perform(digit(8));
      expect(state(editor).waiting).toBe(1);
      expect(submit.mock.calls).toEqual([original, original, original]);
    }

    submission.resolve(await rust.submit(...original));
    await vi.advanceTimersByTimeAsync(0);
    await editor.perform({ do: "confirm" });
    expect(submit.mock.calls.slice(0, 3)).toEqual([original, original, original]);
    if (resumeInput) {
      expect(submit).toHaveBeenCalledTimes(4);
      const [next] = submit.mock.calls[3] ?? [];
      expect(next?.operation).not.toBe(original[0].operation);
      expect(next?.expected).toBe("1");
      expect(state(editor).page).toMatchObject({
        score: { revision: "2" },
        lastOperation: next?.operation,
        canUndo: true,
      });
      expect(notes(editor)).toEqual(["0: 1/8"]);
    } else {
      expect(submit).toHaveBeenCalledTimes(3);
      expect(state(editor).page).toMatchObject({
        score: { revision: "1" },
        lastOperation: original[0].operation,
        canUndo: true,
      });
      expect(notes(editor)).toEqual(["0: 1/3"]);
    }
    expect(state(editor).page.project).toEqual(before.project);
    expect(editor.documentCloseBlock()).toBeNull();
  } finally {
    for (const { delivery } of reads) delivery.reject(new Error("Fixture retired."));
    vi.useRealTimers();
  }
});

test("a typed bar storage failure releases the transfer and preserves the score", async () => {
  let failing = false;
  const submit = vi.fn((intent: Intent, request: PageRequest) => {
    if (failing)
      return Promise.reject(new CallError("projectStorageFailed", "Injected failed read before publication."));
    return rust.submit(intent, request);
  });
  const editor = new Editor(port(submit));
  await editor.open("guitar");
  await editor.perform(digit(3));
  await editor.bars("copy");
  const before = editor.state()?.page;
  expect(before?.clipboard?.token).toBeTruthy();
  failing = true;
  submit.mockClear();
  await editor.bars("clear");
  expect(submit).toHaveBeenCalledTimes(1);
  expect(editor.state()?.barNotice).toBe("Injected failed read before publication.");
  expect(editor.state()?.page).toBe(before);
  expect(editor.documentCloseBlock()).toBeNull();
});

test("late session unavailability cannot release a committed unconfirmed edit", async () => {
  const submitted: [Intent, PageRequest][] = [];
  const first = deferred<Submitted>();
  const written = deferred<void>();
  let available = false;
  const editor = new Editor({
    ...port(async (intent, request) => {
      submitted.push([structuredClone(intent), structuredClone(request)]);
      if (submitted.length === 1) {
        await rust.submit(intent, request);
        written.resolve();
        return first.promise;
      }
      if (!available) throw new Error("unanswered replay");
      return rust.submit(intent, request);
    }),
    read: (session, request) =>
      available
        ? rust.read(session, request)
        : Promise.reject(new CallError("sessionUnavailable", "The host is unavailable.")),
  });
  await editor.open("guitar");
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    void editor.perform(digit(3));
    await written.promise;
    await vi.advanceTimersByTimeAsync(5000);
    expect(editor.state()?.problem?.kind).toBe("lost");
    first.reject(new CallError("sessionUnavailable", "The host is unavailable."));
    await vi.advanceTimersByTimeAsync(0);
    await editor.perform({ do: "cancel" });
    expect(editor.state()?.problem?.kind).toBe("lost");
    expect(editor.documentCloseBlock()).toMatch(/decision/i);
    const count = submitted.length;
    void editor.perform(digit(8));
    await vi.advanceTimersByTimeAsync(0);
    expect(submitted).toHaveLength(count);
    available = true;
    await editor.perform({ do: "confirm" });
    expect(submitted.every((request) => JSON.stringify(request) === JSON.stringify(submitted[0]))).toBe(true);
    expect(editor.state()?.page.score.revision).toBe("1");
    expect(notes(editor)).toEqual(["0: 1/3"]);
  } finally {
    vi.useRealTimers();
  }
});

test("custody lost during the Escape read takes precedence over that read", async () => {
  const first = deferred<Submitted>();
  const sending = deferred<void>();
  const readStarted = deferred<{ session: string; request: PageRequest }>();
  const page = deferred<Page>();
  let calls = 0;
  let checking = false;
  const editor = new Editor({
    ...port(async (intent, request) => {
      if (++calls === 1) {
        await rust.submit(intent, request);
        sending.resolve();
        return first.promise;
      }
      throw new Error("lost reply");
    }),
    read: (session, request) => {
      if (!checking) return rust.read(session, request);
      readStarted.resolve({ session, request });
      return page.promise;
    },
  });
  await editor.open("guitar");
  const original = editor.state()?.page;
  if (!original) throw new Error("No original projection.");
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    void editor.perform(digit(3));
    await sending.promise;
    await vi.advanceTimersByTimeAsync(5000);
    checking = true;
    const checkingResult = editor.perform({ do: "cancel" });
    const requested = await readStarted.promise;
    const advanced = await rust.read(requested.session, requested.request);
    expect(advanced.score.revision).toBe("1");
    first.reject(new CallError("projectUncertain", "The library lost write custody."));
    await vi.advanceTimersByTimeAsync(0);
    page.resolve(advanced);
    await checkingResult;
    expect(editor.project()).toMatchObject({ status: "uncertain", error: "The library lost write custody." });
    expect(editor.state()?.page).toBe(original);
  } finally {
    vi.useRealTimers();
  }
});

test("a matching but inconsistent Undo envelope cannot decide a pending real Undo", async () => {
  const first = deferred<Submitted>();
  const written = deferred<Submitted>();
  const sent: Intent[] = [];
  const editor = new Editor(
    port(async (intent, request) => {
      if (intent.action.do !== "undo") return rust.submit(intent, request);
      sent.push(intent);
      if (sent.length === 1) {
        written.resolve(await rust.submit(intent, request));
        return first.promise;
      }
      const before = projectBeforeUndo;
      if (!before) throw new Error("No pre-Undo projection.");
      return {
        page: before,
        reply: {
          result: "done",
          revision: before.score.revision,
          operation: intent.operation,
          change: { kind: "edited", transaction: "inconsistent", notes: [], events: [] },
        },
      };
    }),
  );
  await editor.open("guitar");
  await editor.perform(digit(3));
  const projectBeforeUndo = editor.state()?.page;
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    void editor.perform({ do: "undo" });
    const undone = await written.promise;
    await vi.advanceTimersByTimeAsync(5000);
    expect(editor.state()?.problem?.kind).toBe("lost");
    expect(editor.state()?.page.score.revision).toBe("1");
    expect(editor.documentCloseBlock()).toMatch(/decision/i);
    first.resolve(undone);
    await vi.advanceTimersByTimeAsync(0);
    await editor.perform({ do: "confirm" });
    expect(editor.state()?.page).toMatchObject({ score: { revision: "2" }, canUndo: false, canRedo: true });
    expect(notes(editor)).toEqual([]);
    expect(sent.every((intent) => intent.operation === sent[0]?.operation)).toBe(true);
  } finally {
    vi.useRealTimers();
  }
});

test("a caret timeout followed by a typed refusal fences queued notes", async () => {
  const readStarted = deferred<void>();
  const first = deferred<Page>();
  const submit = vi.fn(rust.submit);
  let reads = 0;
  let finding = false;
  const editor = new Editor({
    ...rust,
    submit,
    read: (session, request) => {
      if (!finding || reads++ > 1) return rust.read(session, request);
      if (reads === 1) {
        readStarted.resolve();
        return first.promise;
      }
      return Promise.reject(new CallError("unknownName", "The target measure has retired."));
    },
  });
  await editor.open("longGuitar");
  const original = editor.state()?.page;
  finding = true;
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    void editor.perform({ do: "goto", bar: 200 });
    await readStarted.promise;
    void editor.perform(digit(9));
    await vi.advanceTimersByTimeAsync(5000);
    await editor.idle();
    expect(submit).not.toHaveBeenCalled();
    expect(editor.state()?.page).toBe(original);
    await editor.perform({ do: "goto", bar: 50 });
    expect(currentStop(state(editor)).number).toBe(50);
    expect(submit).not.toHaveBeenCalled();
  } finally {
    if (original) first.resolve(original);
    vi.useRealTimers();
  }
});

test.each([
  "ordinary refusal",
  "two refusals",
  "checked placement",
  "wrong bar",
  "timed out attempt",
  "closedSession",
  "sessionUnavailable",
  "projectUncertain",
  "projectUnavailable",
  "badRevision",
  "badAnswer",
  "pending pointer",
  "painted address",
] as const)("a queued absolute bar is independent only of a definitive first caret refusal: %s", async (flow) => {
  const first = deferred<Page>();
  const next = deferred<Page>();
  const firstStarted = deferred<[string, PageRequest]>();
  const nextStarted = deferred<[string, PageRequest]>();
  const reads: [string, PageRequest][] = [];
  const writes: { intent: Intent; bar: number }[] = [];
  const expired = flow === "timed out attempt";
  const accepted = flow === "checked placement";
  const independent = flow === "ordinary refusal" || flow === "two refusals" || accepted;
  const at = (number: number) => ({ number, onset: "first" }) as const;
  let armed = false;
  const editor = new Editor({
    ...rust,
    read: (session, request) => {
      if (!armed) return rust.read(session, request);
      reads.push([session, request]);
      if (request.caret && "number" in request.caret && request.caret.number === 33) {
        nextStarted.resolve([session, request]);
        return next.promise;
      }
      if (expired && reads.length > 1) return Promise.reject(new CallError("unknownName", "The staff is not known."));
      firstStarted.resolve([session, request]);
      return first.promise;
    },
    submit: (intent, request) => {
      if (armed) writes.push({ intent, bar: currentStop(state(editor)).number });
      return rust.submit(intent, request);
    },
  });
  await editor.open("longGuitar");
  const before = state(editor).page;
  const origin = currentStop(state(editor));
  if (expired) vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    armed = true;
    const moving = editor.perform({ do: "goto", bar: 17 });
    const request = await firstStarted.promise;
    expect(reads.map(([, wanted]) => wanted.caret)).toEqual([at(17)]);
    if (flow === "pending pointer") {
      const { view, string } = state(editor);
      void editor.perform({
        do: "click",
        click: {
          score: before.score,
          view,
          staff: before.staff,
          measure: origin.measure,
          onset: origin.onset,
          inside: null,
          string,
          place: null,
          note: null,
        },
      });
    }
    if (!accepted) void editor.perform(right);
    const following = editor.perform({ do: "goto", bar: 33 }, flow === "painted address" ? before.score : undefined);
    if (flow === "two refusals") void editor.perform({ do: "goto", bar: 49 });
    void editor.perform(digit(9));
    const route = Promise.race([nextStarted.promise, editor.idle().then(() => null)]);

    if (expired) await vi.advanceTimersByTimeAsync(5000);
    else if (accepted || flow === "wrong bar") {
      first.resolve(await rust.read(request[0], { ...request[1], caret: at(accepted ? 17 : 18) }));
    } else if (independent || flow === "pending pointer" || flow === "painted address") {
      const refusal = await rust
        .read(request[0], { ...request[1], staff: "missing-staff" })
        .catch((error: unknown) => error);
      if (!(refusal instanceof CallError)) throw new Error("Missing typed Rust Read refusal.");
      expect(refusal).toMatchObject({ reason: "unknownName" });
      first.reject(refusal);
    } else first.reject(new CallError(flow, "This page did not return under a proven authority."));

    const successor = await route;
    expect(writes).toEqual([]);
    if (successor) {
      expect(reads.map(([, wanted]) => wanted.caret)).toEqual([at(17), at(33)]);
      expect(successor[0]).toBe(request[0]);
      if (!accepted) {
        expect(state(editor).page).toBe(before);
        expect(state(editor).problem?.message).toMatch(/never issued/);
      }
      if (flow === "two refusals") next.reject(new CallError("unknownName", "The staff is not known."));
      else next.resolve(await rust.read(...successor));
    }
    await Promise.all([moving, following]);
    await editor.idle();
    expect(Boolean(successor)).toBe(independent);
    expect(state(editor).page.score.session).toBe(before.score.session);
    if (accepted) {
      expect(writes).toEqual([{ bar: 33, intent: expect.objectContaining({ expected: before.score.revision }) }]);
      expect(writes[0]?.intent.operation).not.toBe(before.lastOperation);
      expect(selectedNote(state(editor))?.stop?.fret).toBe(9);
    } else {
      expect(writes).toEqual([]);
      expect(state(editor).page.score.revision).toBe(before.score.revision);
      expect(state(editor).page.lastOperation).toBe(before.lastOperation);
    }
    if (flow === "two refusals") {
      expect(reads.map(([, wanted]) => wanted.caret)).toEqual([at(17), at(33)]);
      expect(state(editor).page).toBe(before);
      expect(currentStop(state(editor))).toEqual(origin);
    } else if (independent) expect(currentStop(state(editor))).toMatchObject({ number: 33, onset: "0" });
    else {
      expect(reads.map(([, wanted]) => wanted.caret)).toEqual(expired ? [at(17), at(17)] : [at(17)]);
      expect(state(editor).page).toBe(before);
      expect(currentStop(state(editor))).toEqual(origin);
    }
    if (flow === "projectUncertain") expect(editor.project().status).toBe("uncertain");
    if (expired) {
      expect(reads[1]).toEqual(request);
      first.resolve(await rust.read(...request));
      await vi.advanceTimersByTimeAsync(0);
      expect(state(editor).page).toBe(before);
      armed = false;
      await editor.perform({ do: "goto", bar: 33 });
      expect(currentStop(state(editor))).toMatchObject({ number: 33, onset: "0" });
    }
  } finally {
    first.reject(new Error("Fixture retired."));
    if (reads.some(([, request]) => request.caret && "number" in request.caret && request.caret.number === 33)) {
      next.reject(new Error("Fixture retired."));
    }
    if (expired) vi.useRealTimers();
  }
});

test("an absolute bar admitted with a draft cannot cross a later definitive caret refusal", async () => {
  const held = deferred<Page>();
  const started = deferred<void>();
  const submissions: Submitted[] = [];
  const reads: PageRequest[] = [];
  let original: Page | undefined;
  const editor = new Editor({
    ...rust,
    read: (session, request) => {
      if (!original) return rust.read(session, request);
      reads.push(request);
      started.resolve();
      return held.promise;
    },
    submit: async (intent, request) => {
      const answer = await rust.submit(intent, request);
      if (!original) return answer;
      submissions.push(answer);
      // The first gesture only confirms the same fret. Keep the exact, still-valid Page object.
      return answer.reply.result === "done" && answer.reply.change.kind === "unchanged"
        ? { ...answer, page: original }
        : answer;
    },
  });
  await editor.open("longGuitar");
  await editor.perform(digit(1));
  await editor.perform({ do: "confirm" });
  await editor.perform(digit(1));
  expect(state(editor).typed).toBe("1");
  original = state(editor).page;
  const moving = editor.perform({ do: "goto", bar: 17 });
  const following = editor.perform({ do: "goto", bar: 33 });
  await started.promise;
  expect(state(editor).page).toBe(original);
  expect(state(editor).typed).toBe("");
  expect(submissions).toHaveLength(1);
  expect(submissions[0]?.reply).toMatchObject({ result: "done", change: { kind: "unchanged" } });
  held.reject(new CallError("unknownName", "The staff is not known."));
  await Promise.all([moving, following]);
  expect(reads).toEqual([expect.objectContaining({ caret: { number: 17, onset: "first" } })]);
  expect(state(editor).page).toBe(original);
  expect(currentStop(state(editor)).number).toBe(1);
});

test("a definitive read refusal after leaving and returning to a tab cannot continue its retired activation", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-refused-navigation-"));
  const writer = startManagedRust(library);
  const held = deferred<Page>();
  const started = deferred<void>();
  const reads: PageRequest[] = [];
  const submit = vi.fn(writer.submit);
  const desk = new DocumentDesk({
    ...writer,
    submit,
    read: (_session, request) => {
      reads.push(request);
      started.resolve();
      return held.promise;
    },
  });
  try {
    await desk.open("longGuitar");
    const initial = desk.state().active;
    await desk.open("guitar");
    const other = desk.state().active;
    if (!initial || !other) throw new Error("Missing tabs.");
    expect(desk.select(initial.id)).toBe(true);
    const before = state(initial.editor).page;
    const otherPage = state(other.editor).page;
    const moving = initial.editor.perform({ do: "goto", bar: 17 });
    await started.promise;
    const following = initial.editor.perform({ do: "goto", bar: 33 });
    expect(desk.select(other.id)).toBe(true);
    expect(desk.select(initial.id)).toBe(true);
    held.reject(new CallError("unknownName", "The staff is not known."));
    await Promise.all([moving, following]);
    expect(reads).toEqual([expect.objectContaining({ caret: { number: 17, onset: "first" } })]);
    expect(state(initial.editor).page).toBe(before);
    expect(currentStop(state(initial.editor)).number).toBe(1);
    expect(state(other.editor).page).toBe(otherPage);
    expect(submit).not.toHaveBeenCalled();
  } finally {
    if (reads.length) held.reject(new Error("Fixture retired."));
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true, force: true });
  }
});

test("a previous definitive read refusal does not let a queued absolute bar survive an abandoned Open", async () => {
  const read = vi.fn(async () => {
    throw new CallError("unknownName", "The staff is not known.");
  });
  const submit = vi.fn(rust.submit);
  const editor = new Editor({
    ...rust,
    read,
    submit,
    open: (score, request) =>
      score === "longGuitar" ? rust.open(score, request) : Promise.reject(new Error("No Open response.")),
  });
  await editor.open("longGuitar");
  const before = state(editor).page;
  await editor.perform({ do: "goto", bar: 17 });
  const opening = editor.open("piano");
  await editor.idle();
  expect(state(editor).problem?.kind).toBe("lost");
  const following = editor.perform({ do: "goto", bar: 33 });
  await editor.perform({ do: "cancel" });
  await Promise.all([opening, following]);
  expect(read).toHaveBeenCalledOnce();
  expect(state(editor).page).toBe(before);
  expect(currentStop(state(editor)).number).toBe(1);
  expect(submit).not.toHaveBeenCalled();
});

describe.each(["preview", "native"] as const)("%s Read adapter", (transport) => {
  const malformed = ["object message", "null message", "missing message", "non-string reason"] as const;
  const checks = [
    ...malformed,
    "healthy Read",
    "Rust refusal",
    "invalidPage",
    "closedSession",
    "sessionUnavailable",
    "projectUncertain",
    "untyped transport rejection",
    "expired Read",
  ] as const;

  test.each(transport === "preview" ? [...checks, "ambiguous envelope" as const] : checks)(
    "only a checked Read or a typed ordinary refusal allows the queued destination: %s",
    async (scenario) => {
      const firstRelease = deferred<void>();
      const nextRelease = deferred<void>();
      const firstStarted = deferred<void>();
      const nextStarted = deferred<void>();
      const firstSettled = deferred<void>();
      const reads: [string, PageRequest][] = [];
      const failures: unknown[] = [];
      const writes: { intent: Intent; bar: number }[] = [];
      const timedOut = scenario === "expired Read";
      const disconnected = new Error("The bridge disconnected.");
      const note = "  The first checked page was refused.  ";
      const at = (number: number) => ({ number, onset: "first" }) as const;
      const answer = async (session: string, request: PageRequest) => {
        reads.push([session, request]);
        const attempt = reads.length;
        if (request.caret && "number" in request.caret && request.caret.number === 33) {
          nextStarted.resolve();
          await nextRelease.promise;
          return { ok: await rust.read(session, request) };
        }
        if (attempt === 1) {
          firstStarted.resolve();
          await firstRelease.promise;
          if (scenario === "untyped transport rejection") throw disconnected;
        }
        if (scenario === "healthy Read" || (timedOut && attempt === 1))
          return { ok: await rust.read(session, request) };
        if (scenario === "ambiguous envelope") {
          return { ok: await rust.read(session, request), error: { reason: "unknownName", message: note } };
        }
        if (scenario === "object message") return { error: { reason: "unknownName", message: { text: note } } };
        if (scenario === "null message") return { error: { reason: "unknownName", message: null } };
        if (scenario === "missing message") return { error: { reason: "unknownName" } };
        if (scenario === "non-string reason") return { error: { reason: 17, message: note } };
        if (scenario === "Rust refusal" || scenario === "untyped transport rejection" || timedOut) {
          const failure = await rust
            .read(session, { ...request, staff: "missing-staff" })
            .catch((error: unknown) => error);
          if (!(failure instanceof CallError)) throw new Error("Missing typed Rust Read refusal.");
          return { error: { reason: failure.reason, message: failure.message } };
        }
        return { error: { reason: scenario, message: note } };
      };
      vi.stubGlobal("isTauri", transport === "native");
      if (transport === "native") {
        vi.stubGlobal("window", {
          __TAURI_INTERNALS__: {
            invoke: async (method: string, { call }: { call: { session: string; page: PageRequest } }) => {
              expect(method).toBe("read");
              const reply = await answer(call.session, call.page);
              if ("error" in reply) throw reply.error;
              return reply.ok;
            },
          },
        });
      } else {
        vi.stubGlobal("fetch", async (path: string, init: RequestInit) => {
          expect(path).toBe("/session");
          const request = JSON.parse(String(init.body)) as { call: string; session: string; page: PageRequest };
          expect(request.call).toBe("read");
          return Response.json(await answer(request.session, request.page));
        });
      }
      const adapter = connect();
      const editor = new Editor({
        ...rust,
        read: (session, request) => {
          const first = reads.length === 0;
          return adapter
            .read(session, request)
            .catch((error: unknown) => {
              failures.push(error);
              throw error;
            })
            .finally(() => {
              if (first) firstSettled.resolve();
            });
        },
        submit: (intent, request) => {
          writes.push({ intent, bar: currentStop(state(editor)).number });
          return rust.submit(intent, request);
        },
      });
      try {
        await editor.open("longGuitar");
        const before = state(editor).page;
        if (timedOut) vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
        const moving = editor.perform({ do: "goto", bar: 17 });
        await firstStarted.promise;
        expect(reads.map(([, request]) => request.caret)).toEqual([at(17)]);
        const following = editor.perform({ do: "goto", bar: 33 });
        if (scenario !== "healthy Read") void editor.perform(digit(9));
        const route = Promise.race([nextStarted.promise.then(() => true), editor.idle().then(() => false)]);
        if (timedOut) await vi.advanceTimersByTimeAsync(5000);
        else firstRelease.resolve();
        const successor = await route;
        expect(currentStop(state(editor)).number).toBe(scenario === "healthy Read" ? 17 : 1);
        expect(writes).toEqual([]);
        nextRelease.resolve();
        await Promise.all([moving, following]);
        await editor.idle();
        expect(writes).toEqual([]);
        const allowSuccessor = scenario === "healthy Read" || scenario === "Rust refusal" || scenario === "invalidPage";
        expect(successor).toBe(allowSuccessor);
        expect(reads.map(([, request]) => request.caret)).toEqual(
          allowSuccessor
            ? [at(17), at(33)]
            : timedOut || scenario === "untyped transport rejection"
              ? [at(17), at(17)]
              : [at(17)],
        );
        expect(reads.every(([session]) => session === before.score.session)).toBe(true);
        expect(state(editor).page.score.revision).toBe(before.score.revision);
        if (scenario === "ambiguous envelope" || malformed.some((bad) => bad === scenario)) {
          expect(failures).toEqual([
            expect.objectContaining({
              reason: "badAnswer",
              message: "The score page returned an invalid error reply.",
            }),
          ]);
          expect(failures[0]).toBeInstanceOf(CallError);
        } else if (scenario === "healthy Read") expect(failures).toEqual([]);
        else if (scenario === "untyped transport rejection") {
          expect(failures).toHaveLength(2);
          expect(failures[0]).toBe(disconnected);
          expect(failures[1]).toMatchObject({ reason: "unknownName" });
        } else if (scenario === "Rust refusal" || timedOut) {
          expect(failures).toEqual([
            expect.objectContaining({ reason: "unknownName", message: expect.stringContaining("missing-staff") }),
          ]);
        } else expect(failures).toEqual([expect.objectContaining({ reason: scenario, message: note })]);
        if (allowSuccessor) {
          expect(currentStop(state(editor))).toMatchObject({ number: 33, onset: "0" });
          await editor.perform(digit(9));
          expect(writes).toEqual([{ bar: 33, intent: expect.objectContaining({ expected: before.score.revision }) }]);
          expect(state(editor).page.lastOperation).toBe(writes[0]?.intent.operation);
          expect(selectedNote(state(editor))?.stop?.fret).toBe(9);
        } else {
          expect(state(editor).page).toBe(before);
          expect(currentStop(state(editor))).toMatchObject({ number: 1, onset: "0" });
        }
        if (timedOut) {
          firstRelease.resolve();
          await firstSettled.promise;
          expect(state(editor).page).toBe(before);
        }
      } finally {
        firstRelease.resolve();
        nextRelease.resolve();
        if (timedOut) vi.useRealTimers();
        vi.unstubAllGlobals();
      }
    },
  );
});

test("a refused new bar Copy releases its reservation without replacing the prior clipboard", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor(port(submit));
  await editor.open("guitarDuo");
  await editor.bars("copy");
  const original = editor.state()?.page.clipboard;
  expect(original?.token).toBeTruthy();
  submit.mockRejectedValueOnce(new CallError("projectStorageFailed", "Copy did not reach publication."));
  await editor.bars("copy");
  expect(editor.state()?.barNotice).toBe("Copy did not reach publication.");
  expect(editor.state()?.page.clipboard).toEqual(original);
  expect(editor.documentCloseBlock()).toBeNull();
  await editor.perform({ do: "goto", bar: 2 });
  await editor.bars("paste");
  expect(submit.mock.calls.at(-1)?.[0].action).toMatchObject({ command: "paste", clipboard: original?.token });
  expect(editor.state()?.page.canUndo).toBe(true);
});

test("a typed closed session retires its score rather than inviting another send", async () => {
  const submit = vi.fn(() => Promise.reject(new CallError("closedSession", "The owning session has closed.")));
  const editor = new Editor(port(submit));
  await editor.open("guitar");
  await editor.perform(digit(3));
  expect(editor.state()?.problem?.message).toBe("The owning session has closed.");
  await editor.perform(digit(4));
  expect(submit).toHaveBeenCalledTimes(1);
});

test.each(["accent", "undo", "redo"] as const)(
  "a silent %s saturates delivery without inventing a second operation",
  async (kind) => {
    const held: ReturnType<typeof deferred<Submitted>>[] = [];
    const sent: [Intent, PageRequest][] = [];
    let fault = false;
    const editor = new Editor(
      port((intent, request) => {
        if (fault) {
          const reply = deferred<Submitted>();
          sent.push([structuredClone(intent), structuredClone(request)]);
          held.push(reply);
          return reply.promise;
        }
        if (held.length) sent.push([structuredClone(intent), structuredClone(request)]);
        return rust.submit(intent, request);
      }),
    );
    await editor.open("guitar");
    await editor.perform(digit(3));
    if (kind === "redo") await editor.perform({ do: "undo" });
    const before = state(editor);
    fault = true;
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      if (kind === "accent") {
        const edit = techniqueEdit(before, "accent");
        if (!edit) throw new Error("Accent is not available.");
        void editor.perform(edit, before.page.score, () => true);
      } else {
        void editor.perform({ do: kind });
      }
      await vi.advanceTimersByTimeAsync(15_000);
      expect(editor.state()?.problem?.kind).toBe("lost");
      expect(sent).toHaveLength(3);
      void editor.perform({ do: "confirm" });
      await vi.advanceTimersByTimeAsync(5000);
      expect(sent).toHaveLength(4);
      for (let count = 0; count < 2; count += 1) {
        await editor.perform({ do: "confirm" });
        expect(sent).toHaveLength(4);
        expect(editor.documentCloseBlock()).toMatch(/decision/i);
      }
      for (const reply of held) reply.reject(new Error("Fixture delivery retired."));
      await vi.advanceTimersByTimeAsync(0);
      fault = false;
      await editor.perform({ do: "confirm" });
      expect(sent).toHaveLength(5);
      expect(sent.every((request) => JSON.stringify(request) === JSON.stringify(sent[0]))).toBe(true);
      expect(editor.state()?.page.score.revision).toBe(String(BigInt(before.page.score.revision) + 1n));
      expect(editor.state()?.page.canRedo).toBe(kind === "undo");
      if (kind === "accent") expect(selectedNote(state(editor))?.articulation).toBe("accent");
      else expect(notes(editor)).toEqual(kind === "undo" ? [] : ["0: 1/3"]);
    } finally {
      for (const reply of held) reply.reject(new Error("Fixture delivery retired."));
      vi.useRealTimers();
    }
  },
);

test("a later definite bar reply cannot rule out the older delivery", async () => {
  const first = deferred<Submitted>();
  const calls: [Intent, PageRequest][] = [];
  let delayed = false;
  const editor = new Editor(
    port((intent, request) => {
      if (!delayed) return rust.submit(intent, request);
      calls.push([structuredClone(intent), structuredClone(request)]);
      return calls.length === 1
        ? first.promise
        : Promise.reject(new CallError("projectStorageFailed", "This replay stopped before publication."));
    }),
  );
  await editor.open("guitar");
  await editor.perform(digit(3));
  delayed = true;
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const clearing = editor.bars("clear");
    await vi.advanceTimersByTimeAsync(5000);
    await clearing;
    expect(calls).toHaveLength(2);
    expect(calls[1]).toEqual(calls[0]);
    expect(editor.documentCloseBlock()).toBeTruthy();
    expect(notes(editor)).toEqual(["0: 1/3"]);
    const original = calls[0];
    if (!original) throw new Error("Missing first Clear request.");
    first.resolve(await rust.submit(...original));
    await editor.perform({ do: "cancel" });
    expect(notes(editor)).toEqual([]);
    expect(editor.state()?.page.score.revision).toBe("2");
    expect(editor.documentCloseBlock()).toBeNull();
  } finally {
    first.reject(new Error("Fixture delivery retired."));
    vi.useRealTimers();
  }
});

test.each(["tabbed", "scratchDirty"] as const)(
  "a true mounted Undo with malformed %s cannot settle the held original",
  async (field) => {
    const held = deferred<Submitted>();
    const committed = deferred<Submitted>();
    const attempts: [Intent, PageRequest][] = [];
    const library = await mkdtemp(join(tmpdir(), "too-loud-mounted-undo-"));
    const writer = startManagedRust(library);
    const desk = new DocumentDesk({
      ...writer,
      submit: async (intent, request) => {
        if (intent.action.do !== "undo") return writer.submit(intent, request);
        attempts.push([intent, request]);
        if (attempts.length === 1) {
          committed.resolve(await writer.submit(intent, request));
          return held.promise;
        }
        const authoritative = await writer.submit(intent, request);
        const invalid = structuredClone(authoritative);
        if (field === "tabbed") Object.defineProperty(invalid.page, "tabbed", { value: false });
        else Reflect.deleteProperty(invalid.page, "scratchDirty");
        return invalid;
      },
    });
    try {
      await desk.start();
      const document = desk.state().active;
      if (!document) throw new Error("Missing mounted editor.");
      const { editor, id } = document;
      await editor.perform(digit(3));
      const previous = state(editor).page;
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
      void editor.perform({ do: "undo" });
      const real = await committed.promise;
      await vi.advanceTimersByTimeAsync(5000);
      await editor.idle();
      expect(attempts.length).toBeGreaterThan(1);
      expect(attempts.every((request) => JSON.stringify(request) === JSON.stringify(attempts[0]))).toBe(true);
      expect(state(editor).page).toBe(previous);
      expect(state(editor).problem?.kind).toBe("lost");
      expect(editor.documentCloseBlock()).toMatch(/decision/i);
      await desk.requestClose(id);
      expect(desk.state().active?.id).toBe(id);
      expect(desk.state().closing).toBe(false);
      expect(desk.state().prompt).toBeNull();
      held.resolve(real);
      await vi.advanceTimersByTimeAsync(0);
      await editor.perform({ do: "confirm" });
      expect(state(editor).page).toMatchObject({ score: { revision: "2" }, canUndo: false, canRedo: true });
      expect(state(editor).problem).toBeNull();
      expect(notes(editor)).toEqual([]);
      expect(editor.documentCloseBlock()).toBeNull();
    } finally {
      held.reject(new Error("Fixture delivery retired."));
      vi.useRealTimers();
      writer.end();
      await writer.exited;
      await rm(library, { recursive: true, force: true });
    }
  },
);

test.each([
  ["without project", "genuine Undo"],
  ["with another project", "genuine Undo"],
  ["with an unexpected project", "genuine Undo"],
  ["without project", "late custody"],
  ["with another project", "late custody"],
] as const)("a mounted Undo %s cannot adopt the reply's ownership before %s", async (change, outcome) => {
  const held = deferred<Submitted>();
  const committed = deferred<Submitted>();
  const replacement = deferred<Submitted>();
  const attempts: [Intent, PageRequest][] = [];
  const library = await mkdtemp(join(tmpdir(), "too-loud-undo-project-owner-"));
  const writer = startManagedRust(library);
  const desk = new DocumentDesk({
    ...writer,
    submit: async (intent, request) => {
      if (intent.action.do !== "undo") return writer.submit(intent, request);
      attempts.push([intent, request]);
      if (attempts.length === 1) {
        committed.resolve(await writer.submit(intent, request));
        return held.promise;
      }
      if (attempts.length > 2) throw new Error("The later delivery had no answer.");
      const authoritative = await writer.submit(intent, request);
      const invalid = structuredClone(authoritative);
      if (change === "without project") Reflect.deleteProperty(invalid.page, "project");
      else Object.assign(invalid.page, { project: { id: "99", dirty: true } });
      replacement.resolve(invalid);
      return invalid;
    },
  });
  try {
    await desk.start();
    const document = desk.state().active;
    if (!document) throw new Error("Missing mounted editor.");
    const { editor, id } = document;
    await editor.perform(digit(3));
    const managed = change !== "with an unexpected project";
    const scratch = state(editor).page;
    expect(scratch.project).toBeUndefined();
    if (managed) await desk.save(id);
    const before = state(editor).page;
    expect(before.project?.id).toBe(managed ? "1" : undefined);
    expect(before.score).toMatchObject({ session: scratch.score.session, revision: scratch.score.revision });
    expect(before.canUndo).toBe(true);
    expect(before.canRedo).toBe(false);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    void editor.perform({ do: "undo" });
    const real = await committed.promise;
    expect(real.reply).toMatchObject({ result: "done", change: { kind: "undone" } });
    await vi.advanceTimersByTimeAsync(5000);
    const wrong = await replacement.promise;
    await editor.idle();
    expect(wrong.reply).toEqual(real.reply);
    expect(wrong.page.tabbed).toBe(true);
    expect(wrong.page.scratchDirty).toBe(real.page.scratchDirty);
    const { project: _wrongProject, ...wrongScore } = wrong.page;
    const { project: _realProject, ...realScore } = real.page;
    expect(wrongScore).toEqual(realScore);
    expect(attempts.every((request) => JSON.stringify(request) === JSON.stringify(attempts[0]))).toBe(true);
    const waiting = state(editor);

    if (outcome === "late custody") {
      const error = new CallError("projectUncertain", "The matching delivery could no longer confirm custody.");
      held.reject(error);
      await vi.advanceTimersByTimeAsync(0);
      await editor.idle();
      expect(editor.project()).toMatchObject({ status: "uncertain", error: error.message });
      expect(state(editor).page).toBe(before);
      await desk.requestClose(id);
      expect(desk.state().prompt).toMatchObject({ id, uncertain: true });
    } else {
      expect(waiting.page).toBe(before);
      expect(waiting.problem?.kind).toBe("lost");
      expect(editor.documentCloseBlock()).toMatch(/decision/i);
      await desk.requestClose(id);
      expect(desk.state().prompt).toBeNull();
      expect(desk.state().active?.id).toBe(id);
      held.resolve(real);
      await vi.advanceTimersByTimeAsync(0);
      await editor.perform({ do: "confirm" });
      const undone = state(editor).page;
      expect(undone).toMatchObject({
        score: { session: before.score.session, revision: "2" },
        canUndo: false,
        canRedo: true,
      });
      expect(undone.project).toEqual(managed ? { id: "1", dirty: true } : undefined);
      expect(notes(editor)).toEqual([]);
      expect(editor.documentCloseBlock()).toBeNull();
      if (managed) {
        await desk.save(id);
        expect(state(editor).page).toMatchObject({
          project: { id: "1", dirty: false },
          score: { session: before.score.session, revision: "2" },
          canUndo: false,
          canRedo: true,
        });
        await desk.open("piano");
        const opened = desk.state().active;
        if (!opened || opened.id === id) throw new Error("Missing fresh score.");
        expect(state(opened.editor).page.project).toBeUndefined();
        expect(state(editor).page.project).toEqual({ id: "1", dirty: false });
      }
    }
    expect(waiting.page).toBe(before);
    expect(waiting.problem?.kind).toBe("lost");
  } finally {
    held.reject(new Error("Fixture delivery retired."));
    vi.useRealTimers();
    writer.end();
    await writer.exited;
    await rm(library, { recursive: true, force: true });
  }
});

test.each(["same project", "another project"] as const)(
  "a mounted Redo takes restored voice placement only from the %s",
  async (scope) => {
    const library = await mkdtemp(join(tmpdir(), "too-loud-voice-owner-"));
    const writer = startManagedRust(library);
    const placement = vi.fn(async (session: string, request: PageRequest) => {
      const page = await writer.read(session, request);
      return scope === "same project" ? page : { ...page, project: { id: "99", dirty: true } };
    });
    let placing = false;
    const desk = new DocumentDesk({
      ...writer,
      read: (session, request) =>
        placing && request.voice === 4 ? placement(session, request) : writer.read(session, request),
    });
    try {
      await desk.start();
      const document = desk.state().active;
      if (!document) throw new Error("Missing mounted editor.");
      const { editor, id } = document;
      await desk.save(id);
      const before = state(editor).page;
      expect(before.project).toEqual({ id: "1", dirty: false });
      const { draft, result } = await structure(editor, { do: "addVoice", staff: before.staff, voice: 4 });
      expect(result).toEqual({ kind: "applied" });
      expect(editor.finishStructure(draft)).toBe(true);
      await editor.perform({ do: "undo" });
      expect(state(editor).page.voice).toBe(1);
      expect(state(editor).page.canRedo).toBe(true);
      placing = true;
      await editor.perform({ do: "redo" });
      expect(placement).toHaveBeenCalledTimes(1);
      expect(state(editor).page).toMatchObject({
        project: { id: "1", dirty: true },
        score: { session: before.score.session, revision: "3" },
        voice: scope === "same project" ? 4 : 1,
        canRedo: false,
      });
    } finally {
      writer.end();
      await writer.exited;
      await rm(library, { recursive: true, force: true });
    }
  },
);
