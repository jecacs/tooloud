import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { type Click, currentCell, currentStop, Editor, selectedNote } from "../src/editor/editor.ts";
import { gestureFor } from "../src/editor/keys.ts";
import { describe as describePosition } from "../src/editor/words.ts";
import type { ScoreChoice } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
let editor: Editor;

beforeEach(() => {
  rust = startRust();
  editor = new Editor(rust);
});
afterEach(() => rust.end());

const now = () => {
  const state = editor.state();
  if (!state) throw new Error("no score is open");
  return state;
};

/** Presses keys as a browser reports them, such as "2", "Enter" or "Alt+ArrowDown". */
async function press(...keys: string[]): Promise<void> {
  for (const text of keys) {
    const parts = text.split("+");
    const key = parts.pop() || "+";
    const gesture = gestureFor(
      {
        key,
        code: "",
        ctrlKey: parts.includes("Ctrl"),
        metaKey: false,
        altKey: parts.includes("Alt"),
        shiftKey: parts.includes("Shift"),
      },
      false,
    );
    if (!gesture || gesture.do === "toggleTie") throw new Error(`unexpected typing key ${text}`);
    // Not waiting is the point: a musician does not wait either.
    void editor.perform(gesture);
  }
  await editor.idle();
}

const open = (score: ScoreChoice = "guitar") => editor.open(score);

/** Every stored event of the first staff: bar, onset, value and its notes. */
const music = () =>
  now().page.score.parts[0]?.staves[0]?.bars.flatMap(({ voices }, index) =>
    (voices[0]?.cells ?? []).flatMap((cell) => {
      if (cell.kind === "space") return [];
      const notes = cell.kind === "notes" ? cell.notes : [];
      return [
        {
          bar: (now().page.score.measures[index]?.number ?? 0) as number,
          onset: cell.onset,
          value: cell.value.base,
          event: cell.event,
          notes: notes.map(({ note, written, midi, stop }) => ({
            note,
            written: written && `${written.step}${"♯".repeat(Math.max(0, written.alteration))}${written.octave}`,
            midi,
            at: stop && `${stop.string}/${stop.fret}`,
          })),
        },
      ];
    }),
  );

describe("the first walkthrough", () => {
  test("one note keeps its name through a fret, a string, undo and redo", async () => {
    await open();
    const revision = BigInt(now().page.score.revision);
    await press("0");
    const [entered] = music() ?? [];
    const note = entered?.notes[0]?.note;
    const at = (written: string, midi: number, stop: string) => [
      { bar: 1, onset: "0", value: "quarter", event: entered?.event, notes: [{ note, written, midi, at: stop }] },
    ];
    expect(note).toBeTruthy();
    expect(music()).toEqual(at("E5", 64, "1/0"));
    expect(BigInt(now().page.score.revision)).toBe(revision + 1n);

    await press("2", "Enter");
    expect(music()).toEqual(at("F♯5", 66, "1/2"));
    expect(BigInt(now().page.score.revision)).toBe(revision + 2n);

    await press("Alt+ArrowDown");
    expect(music()).toEqual(at("F♯5", 66, "2/7"));
    expect(now()).toMatchObject({ string: 2, selected: note });

    await press("Ctrl+z");
    expect(music()).toEqual(at("F♯5", 66, "1/2"));
    expect(now()).toMatchObject({ string: 1, selected: note });

    await press("Ctrl+y");
    expect(music()).toEqual(at("F♯5", 66, "2/7"));
    expect(BigInt(now().page.score.revision)).toBe(revision + 5n);
  });

  test("the whole sequence works without a pause between the keys", async () => {
    await open();
    await press("0", "2", "Enter", "Alt+ArrowDown", "Ctrl+z", "Ctrl+y");
    expect(music()).toMatchObject([{ notes: [{ written: "F♯5", midi: 66, at: "2/7" }] }]);
    expect(now().page.score.revision).toBe("5");
  });

  test("fret 23 is refused beside the music and changes nothing", async () => {
    await open();
    await press("0");
    const before = { music: music(), revision: now().page.score.revision, page: now().page };
    await press("2", "3");
    expect(now().problem).toEqual({
      kind: "refused",
      message: "There is no fret 23. The highest fret is 22.",
    });
    expect(music()).toEqual(before.music);
    expect(now().page).toMatchObject({ canUndo: true, canRedo: false, score: { revision: before.revision } });
    // The next fret goes to the same place, without a click in between.
    await press("5");
    expect(now().problem).toBeNull();
    expect(music()).toMatchObject([{ onset: "0", notes: [{ at: "1/5" }] }]);
  });
});

describe("a fret of two digits", () => {
  test("is one gesture and one step of the history", async () => {
    await open();
    await press("1", "2");
    expect(music()).toMatchObject([{ notes: [{ written: "E6", midi: 76, at: "1/12" }] }]);
    expect(now().page.score.revision).toBe("1");
    await press("Ctrl+z");
    expect(music()).toEqual([]);
  });

  test("shows its first digit and waits without a clock", async () => {
    await open();
    await press("1");
    expect(now().typed).toBe("1");
    expect(now().page.score.revision).toBe("0");
    await press("Escape");
    expect(now()).toMatchObject({ typed: "", page: { score: { revision: "0" } } });
    await press("1", "Backspace", "2", "Enter");
    expect(music()).toMatchObject([{ notes: [{ at: "1/2" }] }]);
  });

  test("undo takes back a waiting digit, and redo survives it", async () => {
    await open();
    await press("5", "1", "Ctrl+z");
    expect(now()).toMatchObject({ typed: "", page: { score: { revision: "1" } } });
    expect(music()).toMatchObject([{ notes: [{ at: "1/5" }] }]);
    await press("Ctrl+z", "1", "Ctrl+y");
    expect(music()).toMatchObject([{ notes: [{ at: "1/5" }] }]);
    expect(now()).toMatchObject({ typed: "", problem: null, page: { score: { revision: "3" } } });
  });

  test("a waiting digit is entered before the caret moves on", async () => {
    await open();
    await press("2", "ArrowRight", "7");
    expect(music()).toMatchObject([
      { onset: "0", notes: [{ at: "1/2" }] },
      { onset: "1", notes: [{ at: "1/7" }] },
    ]);
    expect(currentStop(now())).toMatchObject({ number: 1, onset: "1" });
  });
});

test("a short riff with a rest, a chord and other lengths needs only the keyboard", async () => {
  await open();
  await press("0", "ArrowRight", "r", "ArrowRight", "0", "ArrowDown", "0", "ArrowRight");
  // An eighth note on string 3 in the last beat, then its neighbour.
  await press("-", "ArrowDown", "2", "ArrowRight", "4");
  expect(music()).toMatchObject([
    { onset: "0", value: "quarter", notes: [{ written: "E5", at: "1/0" }] },
    { onset: "1", value: "quarter", notes: [] },
    {
      onset: "2",
      value: "quarter",
      notes: [
        { written: "E5", midi: 64 },
        { written: "B4", midi: 59 },
      ],
    },
    { onset: "3", value: "eighth", notes: [{ at: "3/2" }] },
    { onset: "7/2", value: "eighth", notes: [{ at: "3/4" }] },
  ]);
  expect(selectedNote(now())?.stop).toEqual({ string: 3, fret: 4 });
});

describe("the staff", () => {
  test("a pitch written on the staff is the same music as a fret on the TAB", async () => {
    await open();
    // From the middle line the nearest E lies in the top space.
    await press("Ctrl+ArrowUp", "e");
    expect(music()).toMatchObject([{ onset: "0", value: "quarter", notes: [{ written: "E5", midi: 64, at: "1/0" }] }]);
    const name = selectedNote(now())?.note;

    // One place up is F, and G major makes it F sharp.
    await press("ArrowUp", "Enter");
    expect(music()).toMatchObject([{ notes: [{ note: name, written: "F♯5", midi: 66, at: "1/2" }] }]);
    expect(now().page.score.revision).toBe("2");

    // The same pitch again is no change.
    await press("Enter");
    expect(now().page.score.revision).toBe("2");
  });

  test("Enter preserves an existing natural, and typing its letter uses the key signature", async () => {
    await open();
    await press("1", "Enter", "Ctrl+ArrowUp");
    const note = selectedNote(now())?.note;
    expect(note).toBeTruthy();
    expect(describePosition(now())).toBe("beat 1, at F5: F5, sounds F4, string 1 fret 1, quarter");
    await press("Enter");
    expect(selectedNote(now())).toMatchObject({ note, written: { step: "F", alteration: 0, octave: 5 } });
    expect(music()).toMatchObject([{ notes: [{ written: "F5", midi: 65, at: "1/1" }] }]);
    expect(now().page).toMatchObject({ score: { revision: "1" }, canUndo: true, canRedo: false });

    await press("f");
    expect(music()).toMatchObject([{ notes: [{ note, written: "F♯5", midi: 66, at: "1/2" }] }]);
    expect(now().page.score.revision).toBe("2");
  });

  test("a pitch that the string cannot play offers the others and waits", async () => {
    await open();
    await press("0", "Ctrl+ArrowUp", "ArrowDown", "Enter");
    expect(now().problem).toMatchObject({
      kind: "choose",
      choices: [
        { string: 2, fret: 3 },
        { string: 3, fret: 7 },
        { string: 4, fret: 12 },
        { string: 5, fret: 17 },
        { string: 6, fret: 22 },
      ],
    });
    expect(now().page.score.revision).toBe("1");
    await press("ArrowDown", "Enter");
    expect(music()).toMatchObject([{ notes: [{ written: "D5", midi: 62, at: "3/7" }] }]);
    expect(now().page.score.revision).toBe("2");
    await press("Ctrl+ArrowDown");
    expect(now()).toMatchObject({ view: "tab", string: 3, problem: null });
  });
});

describe("a chord on the staff", () => {
  test("a second pitch asks for a free string, and the caret then finds each tone", async () => {
    await open();
    await press("Ctrl+ArrowUp", "e", "ArrowDown", "ArrowDown", "ArrowDown", "Shift+Enter");
    // B4 lies below string 1, which plays the E already.
    expect(now().problem).toMatchObject({
      kind: "choose",
      choices: [
        { string: 2, fret: 0 },
        { string: 3, fret: 4 },
        { string: 4, fret: 9 },
        { string: 5, fret: 14 },
        { string: 6, fret: 19 },
      ],
    });
    await press("Enter");
    const [chord] = music() ?? [];
    expect(chord?.notes).toMatchObject([
      { written: "E5", midi: 64, at: "1/0" },
      { written: "B4", midi: 59, at: "2/0" },
    ]);
    const [e, b] = chord?.notes.map(({ note }) => note) ?? [];
    expect(now().selected).toBe(b);
    await press("ArrowUp", "ArrowUp");
    expect(now().selected).toBe(b);
    await press("ArrowUp");
    expect(now().selected).toBe(e);
    // The TAB shows the same notes, each on its string.
    await press("Ctrl+ArrowDown");
    expect(now()).toMatchObject({ view: "tab", string: 1, selected: e });
    await press("ArrowDown");
    expect(now()).toMatchObject({ string: 2, selected: b });
  });

  test("a higher pitch does not take the string that already sounds", async () => {
    await open();
    await press("Ctrl+ArrowUp", "e", "ArrowUp", "ArrowUp", "Shift+Enter");
    expect(now().problem).toMatchObject({
      kind: "choose",
      choices: [
        { string: 2, fret: 8 },
        { string: 3, fret: 12 },
        { string: 4, fret: 17 },
        { string: 5, fret: 22 },
      ],
    });
    await press("Escape");
    expect(now()).toMatchObject({ problem: null, page: { score: { revision: "1" } } });
  });
});

test("a choice holds what was typed before it was seen, and then everything finds its place", async () => {
  await open();
  await press("Ctrl+ArrowUp", "c", "ArrowRight", "e", "ArrowRight", "Enter");
  // The Enter was no answer to a question that nobody had seen.
  expect(now()).toMatchObject({ problem: { kind: "choose", picked: 0 }, page: { score: { revision: "0" } } });
  await press("r");
  expect(now()).toMatchObject({ problem: { kind: "choose" }, page: { score: { revision: "0" } } });
  await press("ArrowDown", "Enter");
  expect(music()).toMatchObject([
    { onset: "0", notes: [{ written: "C5", at: "3/5" }] },
    { onset: "1", notes: [{ written: "E5", at: "3/9" }] },
    { onset: "2", notes: [] },
  ]);
  expect(now().problem).toBeNull();
});

test("a changed tone of a chord is offered only the strings that are free", async () => {
  await open();
  await press("0", "ArrowDown", "0", "ArrowUp", "Ctrl+ArrowUp", "ArrowDown", "Enter");
  const { problem } = now();
  expect(problem?.kind === "choose" && problem.choices.map(({ string }) => string)).toEqual([3, 4, 5, 6]);
});

test("a refusal stays until a key is pressed that could have seen it", async () => {
  await open();
  const message = "This would overlap the next note or rest of the same voice.";
  await press("ArrowRight", "5", "ArrowLeft", "+", "7", "ArrowRight");
  expect(now().problem).toEqual({ kind: "refused", message });
  await press("ArrowLeft");
  expect(now().problem).toBeNull();
  // A digit that waits and is refused then does not hold up the key that entered it.
  await press("2", "ArrowRight");
  expect(now().problem).toEqual({ kind: "refused", message });
  expect(currentStop(now()).onset).toBe("1");
});

test("a refusal leaves the window together with what the next gesture does", async () => {
  await open("piano");
  const { score, staff } = now().page;
  const left = score.parts[0]?.staves[1]?.staff ?? "";
  // What the window is told, change by change.
  const seen: string[] = [];
  editor.subscribe(() => seen.push(`${now().problem?.kind ?? "nothing"}, ${now().page.staff}`));
  await press("+");
  expect(seen.at(-1)).toBe(`refused, ${staff}`);
  // There is no beat before the first one, but the message has been read.
  await press("ArrowLeft");
  expect(seen.at(-1)).toBe(`nothing, ${staff}`);
  await press("+");
  expect(seen.at(-1)).toBe(`refused, ${staff}`);
  seen.length = 0;
  // Rust lists the places of the other hand first. The window does not hear of anything before that.
  const [measure, place] = [score.measures[2]?.measure ?? "", { string: null, place: 1, note: null }];
  const click = { score, view: "staff", staff: left, measure, onset: "0", inside: null, ...place } as const;
  await editor.perform({ do: "click", click });
  expect(new Set(seen)).toEqual(new Set([`nothing, ${left}`]));
});

/** A click on string 4 of the TAB, in the empty beat 1½ of bar 3 of the page of now. */
function clickInBar3(): Click {
  const { score, staff, stops } = now().page;
  const stop = stops.find(({ number, within }) => number === 3 && within > 0);
  if (!stop) throw new Error("bar 3 has no place inside of a beat");
  const { measure, onset } = stop;
  return { score, view: "tab", staff, measure, onset, inside: null, string: 4, place: null, note: null };
}

test("a click that waits for a choice still finds its place, and so do the keys after it", async () => {
  await open();
  await press("-", "Ctrl+ArrowUp", "c");
  expect(now().problem?.kind).toBe("choose");
  void editor.perform({ do: "click", click: clickInBar3() });
  await press("5");
  await press("Enter");
  expect(music()).toMatchObject([
    { bar: 1, onset: "0", notes: [{ written: "C5", at: "2/1" }] },
    { bar: 3, onset: "1/2", notes: [{ at: "4/5" }] },
  ]);
});

test("a click during an answer that is under way finds its place too", async () => {
  await open();
  await press("-");
  const click = clickInBar3();
  void editor.perform({ do: "digit", digit: 5 });
  void editor.perform({ do: "click", click });
  await press("7");
  expect(music()).toMatchObject([
    { bar: 1, onset: "0", notes: [{ at: "1/5" }] },
    { bar: 3, onset: "1/2", notes: [{ at: "4/7" }] },
  ]);
});

test("an undo typed before a choice appears does not reach an earlier note", async () => {
  await open();
  await press("5", "ArrowRight", "Ctrl+ArrowUp", "c", "Ctrl+z");
  expect(now()).toMatchObject({ problem: { kind: "choose" }, waiting: 1 });
  await press("Escape");
  expect(music()).toMatchObject([{ onset: "0", notes: [{ at: "1/5" }] }]);
  expect(now()).toMatchObject({ problem: null, waiting: 0 });
  // The next one is a new wish.
  await press("Ctrl+z");
  expect(music()).toEqual([]);
});

test("an undo after a choice without waiting keys works at once", async () => {
  await open();
  await press("5", "ArrowRight", "Ctrl+ArrowUp", "c");
  await press("Escape");
  await press("Ctrl+z");
  expect(music()).toEqual([]);
});

test("a click inside of a beat keeps its place when the answer cuts the beat", async () => {
  await open();
  await press("-");
  const click = { ...clickInBar3(), measure: currentStop(now()).measure, onset: "1/2" };
  void editor.perform({ do: "digit", digit: 5 });
  void editor.perform({ do: "click", click: { ...click, string: 1 } });
  await press("7");
  expect(music()).toMatchObject([
    { onset: "0", notes: [{ at: "1/5" }] },
    { onset: "1/2", notes: [{ at: "1/7" }] },
  ]);
  // The place of the click is filled by the answer, so the next tone joins the chord.
  await press("ArrowRight", "ArrowRight");
  const later = { ...click, score: now().page.score, onset: "3/2", string: 2 };
  expect(currentStop(now()).onset).toBe("3/2");
  void editor.perform({ do: "digit", digit: 5 });
  void editor.perform({ do: "click", click: later });
  await press("7");
  expect(music()?.[2]).toMatchObject({ onset: "3/2", notes: [{ at: "1/5" }, { at: "2/7" }] });
});

test("a click into the middle of a note that an answer made longer finds that note", async () => {
  await open();
  await press("-", "5");
  const click = { ...clickInBar3(), measure: currentStop(now()).measure, onset: "1/2", string: 2 };
  void editor.perform({ do: "length", by: 1 });
  void editor.perform({ do: "click", click });
  await press("7");
  expect(music()).toMatchObject([{ onset: "0", value: "quarter", notes: [{ at: "1/5" }, { at: "2/7" }] }]);
});

test("a click on a note that is gone by then changes no other one", async () => {
  await open();
  await press("-", "0", "ArrowDown", "0");
  const { page, selected } = now();
  const click = { ...clickInBar3(), score: page.score, measure: currentStop(now()).measure, onset: "0" };
  void editor.perform({ do: "delete" });
  void editor.perform({ do: "click", click: { ...click, string: null, note: selected } });
  await press("7");
  expect(music()).toMatchObject([{ notes: [{ at: "1/0" }] }]);
});

describe("changes of what is there", () => {
  test("delete removes a note, then a rest, and leaves empty time", async () => {
    await open();
    await press("5", "Delete");
    expect(music()).toEqual([]);
    await press("r", "Delete");
    expect(music()).toEqual([]);
    expect(now().page.score.revision).toBe("4");
    await press("Delete");
    expect(now().page.score.revision).toBe("4");
  });

  test("a dot comes and goes", async () => {
    await open();
    const dots = () => {
      const cell = currentCell(now());
      return cell.kind === "space" ? null : cell.value.dots;
    };
    await press("5", ".");
    expect([dots(), now().step.dots]).toEqual([1, 1]);
    await press(".");
    expect([dots(), now().step.dots]).toEqual([0, 0]);
  });

  test("a note over a rest and a rest over a note keep the length that was there", async () => {
    await open();
    await press("+", "r", "ArrowRight", "-", "ArrowLeft", "5");
    expect(now().step.base).toBe("quarter");
    expect(music()).toMatchObject([{ onset: "0", value: "half", notes: [{ at: "1/5" }] }]);
    await press("r");
    expect(music()).toMatchObject([{ onset: "0", value: "half", notes: [] }]);
  });

  test("a refused length of a rest does not become the input duration", async () => {
    await open();
    await press("r", "ArrowRight", "5", "ArrowLeft", "+");
    expect(now().problem?.message).toBe("This would overlap the next note or rest of the same voice.");
    expect(now().step.base).toBe("quarter");
  });

  test("two sharps are possible, and a third is refused in words", async () => {
    await open();
    await press("0", "Ctrl+ArrowUp", "Shift+ArrowUp");
    expect(music()).toMatchObject([{ notes: [{ written: "E♯5", midi: 65, at: "1/1" }] }]);
    await press("Shift+ArrowUp");
    expect(music()).toMatchObject([{ notes: [{ written: "E♯♯5", midi: 66, at: "1/2" }] }]);
    await press("Shift+ArrowUp");
    expect(now().problem?.message).toBe("A note has at most two sharps or two flats.");
  });
});

test("the caret goes back over a bar line to the last beat, and stays on the strings that exist", async () => {
  await open("longGuitar");
  await press("Ctrl+End", ...Array(15).fill("Ctrl+ArrowLeft"));
  expect(now().page.score.measures[0]?.number).toBe(currentStop(now()).number);
  await press("ArrowLeft");
  expect(currentStop(now())).toMatchObject({ number: 240, onset: "3" });
  await open();
  await press("Ctrl+ArrowRight", "ArrowLeft");
  expect(currentStop(now())).toMatchObject({ number: 1, onset: "3" });
  await press("ArrowUp");
  expect(now().string).toBe(1);
  await press(...Array(8).fill("ArrowDown"));
  expect(now().string).toBe(6);
});

test("a click on the staff takes the height, and on the other hand of a piano the staff", async () => {
  await open("piano");
  const [, left] = now().page.score.parts[0]?.staves ?? [];
  const measure = now().page.score.measures[2]?.measure ?? "";
  const click = { score: now().page.score, view: "staff", staff: left?.staff ?? "", measure } as const;
  await editor.perform({
    do: "click",
    click: { ...click, onset: "0", inside: { cell: 0, within: 0.1 }, string: null, place: 1, note: null },
  });
  expect(now()).toMatchObject({ place: 1, page: { staff: left?.staff } });
  await press("Enter");
  // The lowest space of the bass clef.
  expect(selectedNote(now())).toMatchObject({ written: { step: "A", octave: 2 } });
});

test("a click beyond the last place that a guitar can play takes that place", async () => {
  await open();
  const { score, staff } = now().page;
  const measure = score.measures[0]?.measure ?? "";
  const click = { score, view: "staff", staff, measure, onset: "0", inside: null, string: null, note: null } as const;
  // The open string 6 is a written E3 on place -7, and fret 22 of string 1 is a D7 on place 20.
  for (const [clicked, place, pitch] of [
    [-7, -7, "E3"],
    [-8, -7, "E3"],
    [19, 19, "C7"],
    [20, 20, "D7"],
    [21, 20, "D7"],
    [24, 20, "D7"],
  ] as const) {
    await editor.perform({ do: "click", click: { ...click, place: clicked } });
    expect(now().place).toBe(place);
    expect(describePosition(now())).toBe(`beat 1, at ${pitch}: empty`);
  }
  await press("Enter");
  expect(music()).toMatchObject([{ onset: "0", notes: [{ written: "D7", midi: 86, at: "1/22" }] }]);
});

describe("what does not fit is refused, and the caret stays where it was", () => {
  test("a quarter on the last eighth of the bar", async () => {
    await open();
    await press("-", "End", "+");
    expect(currentStop(now())).toMatchObject({ number: 1, onset: "7/2" });
    await press("5");
    expect(now().problem).toMatchObject({ message: "This does not fit: the bar ends before the note does." });
    expect(currentStop(now())).toMatchObject({ number: 1, onset: "7/2" });
    expect(now().page).toMatchObject({ canUndo: false, score: { revision: "0" } });
    // An eighth fits, and the caret is still there to take it.
    await press("-", "5");
    expect(music()).toMatchObject([{ onset: "7/2", value: "eighth", notes: [{ at: "1/5" }] }]);
  });

  test("a half note over the next note of the same voice", async () => {
    await open();
    await press("ArrowRight", "5", "ArrowLeft", "+", "7");
    expect(now().problem).toMatchObject({
      message: "This would overlap the next note or rest of the same voice.",
    });
    expect(music()).toMatchObject([{ onset: "1", value: "quarter", notes: [{ at: "1/5" }] }]);
    expect(now().page).toMatchObject({ canUndo: true, canRedo: false, score: { revision: "1" } });
  });
});

test("two notes on one string are written and reported, not refused", async () => {
  await open();
  await press("0", "ArrowDown", "0", "ArrowUp", "Alt+ArrowDown");
  const [chord] = music() ?? [];
  expect(chord?.notes.map(({ at }) => at)).toEqual(["2/5", "2/0"]);
  expect(now().problem).toBeNull();
  expect(selectedNote(now())?.diagnostics).toEqual(["One string cannot sound two notes at once."]);
  expect(now().page.score.revision).toBe("3");
});

test("a fret edits the selected tone when two notes share its string", async () => {
  await open();
  await press("0", "ArrowDown", "0", "ArrowUp", "Alt+ArrowDown");
  const [e, b] = music()?.[0]?.notes ?? [];
  expect(e).toMatchObject({ written: "E5", at: "2/5" });
  expect(b).toMatchObject({ written: "B4", at: "2/0" });
  await press("Ctrl+ArrowUp", "ArrowDown", "ArrowDown", "ArrowDown", "Ctrl+ArrowDown");
  expect(now().selected).toBe(b?.note);

  await press("7");
  expect(music()).toMatchObject([{ notes: [e, { note: b?.note, midi: 66, at: "2/7" }] }]);
  expect(now()).toMatchObject({ selected: b?.note, page: { score: { revision: "4" } } });
  await press("Ctrl+z");
  expect(music()).toMatchObject([{ notes: [e, b] }]);
  expect(now()).toMatchObject({ selected: b?.note, page: { score: { revision: "5" } } });
});

test("longer and shorter begin at the note under the caret", async () => {
  await open();
  await press("-", "0", "ArrowRight");
  expect(currentStop(now()).onset).toBe("1/2");
  await press("+", "+", "ArrowLeft");
  // The input is a half note now, but the note at the caret is an eighth.
  await press("-");
  expect(music()).toMatchObject([{ onset: "0", value: "sixteenth" }]);
  expect(now().step.base).toBe("sixteenth");
});

test("undo leads back to the music that it changed", async () => {
  await open("longGuitar");
  await press("9");
  await press("Ctrl+End");
  expect(currentStop(now()).number).toBe(256);
  expect(now().page.score.measures[0]?.number).toBe(241);
  await press("Ctrl+z");
  expect(currentStop(now())).toMatchObject({ number: 1, onset: "0" });
  expect(now().page.score.measures[0]?.number).toBe(1);
  await press("Ctrl+Home", "Ctrl+End", "Ctrl+Home");
  expect(currentStop(now()).number).toBe(1);
});

test("a click enters the waiting digit first and then moves", async () => {
  await open();
  await press("2");
  const { score, staff, stops } = now().page;
  const target = stops.find(({ number, onset }) => number === 3 && onset === "2");
  if (!target) throw new Error("bar 3 has no third beat");
  const click = {
    score,
    view: "tab",
    staff,
    measure: target.measure,
    inside: null,
    onset: "2",
    string: 4,
    place: null,
    note: null,
  } as const;
  await editor.perform({ do: "click", click });
  expect(music()).toMatchObject([{ bar: 1, onset: "0", notes: [{ at: "1/2" }] }]);
  expect(currentStop(now())).toMatchObject({ number: 3, onset: "2" });
  expect(now().string).toBe(4);
  // The score is older than the note in bar 1, but its names still find the same beat.
  await press("Ctrl+Home");
  await editor.perform({ do: "click", click: { ...click, string: 6 } });
  expect(currentStop(now())).toMatchObject({ number: 3, onset: "2" });
  expect(now().string).toBe(6);
  // The names of another session mean nothing here, even if they sound the same.
  await press("Ctrl+Home", "2", "3");
  const before = now();
  expect(before).toMatchObject({ string: 6, problem: { kind: "refused" } });
  await editor.perform({ do: "click", click: { ...click, score: { ...score, session: "another" } } });
  expect(now()).toBe(before);
});

describe("the other instruments", () => {
  test("a piano has two staves, no TAB and no frets", async () => {
    await open("piano");
    const { revision } = now().page.score;
    await press("Ctrl+ArrowDown", "7");
    expect(now()).toMatchObject({ view: "staff", page: { score: { revision } } });
    const [right, left] = now().page.score.parts[0]?.staves ?? [];
    expect([right?.bars[0]?.clef, left?.bars[0]?.clef]).toEqual(["treble", "bass"]);
    // An empty beat of the right hand takes a pitch without any string.
    await press("Ctrl+End", "g");
    expect(selectedNote(now())).toMatchObject({ written: { step: "G" }, stop: null });
  });

  test("a written C4 of the clarinet sounds a tone lower, once", async () => {
    await open("clarinet");
    const [first] = music() ?? [];
    expect(first?.notes).toMatchObject([{ written: "C4", midi: 58, at: null }]);
  });

  test("the drums keep their names, and the caret walks through a chord", async () => {
    await open("percussion");
    const { revision } = now().page.score;
    const [first] = music() ?? [];
    expect(first?.notes).toMatchObject([
      { written: null, midi: 42 },
      { written: null, midi: 36 },
    ]);
    const start = now().selected;
    await press("ArrowDown");
    expect(now().selected).not.toBe(start);
    await press("ArrowUp");
    expect(now().selected).toBe(start);
    await press("c", "Enter", "Shift+ArrowUp", "7");
    expect(now().page.score.revision).toBe(revision);
  });
});

test("after undo of an insertion the caret still has a place", async () => {
  await open();
  await press("ArrowRight", "ArrowRight", "5", "Ctrl+z");
  expect(currentStop(now())).toMatchObject({ number: 1, onset: "2" });
  expect(currentCell(now()).kind).toBe("space");
  expect(now().selected).toBeNull();
});
