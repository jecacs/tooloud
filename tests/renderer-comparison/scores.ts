/**
 * The scores of the comparison. Each one is a window that the Rust session
 * answered, so both renderers draw exactly what the application would send.
 */
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import type { NoteBase, ScoreWindow } from "@too-loud/notation-adapter";
import type { Edit, Page, PageRequest, Place, ScoreChoice } from "../../apps/desktop/src/session/protocol.ts";

const session = fileURLToPath(new URL("../../apps/desktop/session", import.meta.url));

type Step = (at: (bar: number, onset: string) => Place, page: Page) => Edit;

const value = (base: NoteBase) => ({ base, dots: 0, tuplet: null });

const fret = (bar: number, onset: string, base: NoteBase, string: number, fret: number): Step => {
  return (at) => ({ do: "insertFret", at: at(bar, onset), value: value(base), stop: { string, fret } });
};
const written = (bar: number, onset: string, step: "E" | "F" | "G", alteration: number): Step => {
  const pitch = { step, alteration, octave: 5 } as const;
  return (at) => ({ do: "insertWritten", at: at(bar, onset), value: value("quarter"), pitch, string: 1 });
};
const rest = (bar: number, onset: string): Step => {
  return (at) => ({ do: "insertRest", at: at(bar, onset), value: value("quarter") });
};
/** Adds a note to the event that begins at an onset of a bar. */
const join = (bar: number, onset: string, string: number, fret: number): Step => {
  return (_, page) => {
    const cells = page.score.parts[0]?.staves[0]?.bars[bar - 1]?.voices[0]?.cells;
    const cell = cells?.find((cell) => cell.onset === onset);
    if (cell?.kind !== "notes") throw new Error(`No chord can grow in bar ${bar} at ${onset}.`);
    return { do: "addFret", event: cell.event, stop: { string, fret } };
  };
};

/** A note, a rest, a chord and an open beat, then beams, and frets of two digits. */
const RIFF = [
  fret(1, "0", "quarter", 1, 0),
  rest(1, "1"),
  fret(1, "2", "quarter", 1, 0),
  join(1, "2", 2, 0),
  fret(2, "0", "eighth", 6, 3),
  fret(2, "1/2", "eighth", 5, 2),
  fret(2, "1", "eighth", 4, 0),
  fret(2, "3/2", "eighth", 3, 0),
  fret(2, "2", "half", 2, 0),
  join(2, "2", 1, 3),
  fret(3, "0", "sixteenth", 1, 12),
  fret(3, "1/4", "sixteenth", 1, 10),
  fret(3, "1/2", "eighth", 2, 12),
  fret(3, "2", "quarter", 1, 22),
];

/**
 * Every way to need an accidental, or not to, in G major: the key has F♯, so
 * F♯ is plain, F♮ takes a natural, and the next F♯ takes its sharp back.
 */
const SPELLING = [
  written(1, "0", "F", 1),
  written(1, "1", "F", 0),
  written(1, "2", "F", 0),
  written(1, "3", "F", 1),
  written(2, "0", "F", 1),
  written(2, "1", "G", -1),
  written(2, "2", "G", 0),
  written(2, "3", "F", 2),
  written(3, "0", "F", 1),
  written(3, "1", "G", -2),
  written(3, "2", "E", 1),
];

/** Heads that make room for each other, with and without an accidental, and numbers of different widths. */
const CHORDS = [
  fret(1, "0", "quarter", 1, 0),
  join(1, "0", 2, 3),
  fret(1, "1", "quarter", 1, 12),
  join(1, "1", 2, 0),
  fret(1, "2", "half", 1, 3),
  join(1, "2", 2, 6),
  join(1, "2", 3, 0),
  // The same with the stem on the other side.
  fret(2, "0", "quarter", 4, 0),
  join(2, "0", 5, 3),
  fret(2, "1", "quarter", 6, 10),
  join(2, "1", 5, 3),
];

/** Playable music never does this, but the score has to show it. */
const CONFLICT = [fret(1, "0", "quarter", 1, 0), join(1, "0", 1, 3)];

/** Asks the session for one window after some edits. */
function ask(score: ScoreChoice, first: number, count: number, steps: readonly Step[] = []): ScoreWindow {
  const step = value("quarter");
  const page: PageRequest = { first, count, step, staff: null, voice: 1, caret: null };
  // Each step needs the names that the step before it issued, so the calls are
  // played again from the start. The session issues the same names every time.
  const calls: object[] = [{ call: "open", score, page }];
  let shown = last(calls);
  for (const [index, next] of steps.entries()) {
    const { staff, voice, score } = shown;
    const at = (bar: number, onset: string): Place => {
      const measure = score.measures[bar - first]?.measure;
      if (measure === undefined) throw new Error(`The window has no bar ${bar}.`);
      return { staff, voice, measure, onset };
    };
    const operation = (index + 1).toString(16).padStart(32, "0");
    const action = { do: "edit", edits: [next(at, shown)] };
    const intent = { session: score.session, expected: score.revision, operation, action };
    calls.push({ call: "submit", intent, page });
    shown = last(calls);
  }
  return shown.score;
}

/** Runs the calls in a new session and returns the last page. */
function last(calls: readonly object[]): Page {
  const run = spawnSync("cargo", ["run", "--quiet", "--locked", "--bin", "session-stdio"], {
    cwd: session,
    input: calls.map((call) => `${JSON.stringify(call)}\n`).join(""),
    encoding: "utf8",
    maxBuffer: 2 ** 28,
  });
  const line = run.stdout.trimEnd().split("\n").at(-1) ?? "";
  const { ok } = line ? JSON.parse(line) : {};
  const page: Page | undefined = ok?.reply ? ok.page : ok;
  if (!page || (ok.reply && ok.reply.result !== "done")) throw new Error(`${line}\n${run.stderr}`);
  return page;
}

export function readScores() {
  return {
    blank: ask("guitar", 1, 8),
    riff: ask("guitar", 1, 8, RIFF),
    chords: ask("guitar", 1, 8, CHORDS),
    spelling: ask("guitar", 1, 8, SPELLING),
    conflict: ask("guitar", 1, 8, CONFLICT),
    piano: ask("piano", 1, 4),
    percussion: ask("percussion", 1, 4),
    clarinet: ask("clarinet", 1, 4),
    first16: ask("longGuitar", 1, 16),
    last16: ask("longGuitar", 241, 16),
    last8: ask("longGuitar", 249, 8),
    all256: ask("longGuitar", 1, 256),
  };
}

export type ScoreName = keyof ReturnType<typeof readScores>;
