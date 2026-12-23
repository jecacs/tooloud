import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { currentStop, Editor, type Gesture } from "../src/editor/editor.ts";
import type { Intent, Page, PageRequest, SessionPort, Submitted } from "../src/session/protocol.ts";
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
