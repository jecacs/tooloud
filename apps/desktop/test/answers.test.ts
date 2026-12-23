import { afterEach, beforeEach, expect, test } from "vitest";
import { currentStop, Editor } from "../src/editor/editor.ts";
import type { Intent, Page, PageRequest, SessionPort, Submitted } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;

beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

/** Passes every call to Rust and lets a test hold back or lose an answer. */
function port(submit: (intent: Intent, page: PageRequest) => Promise<Submitted>): SessionPort {
  return { open: rust.open, read: rust.read, close: rust.close, submit };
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
