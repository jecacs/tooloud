import type { Cell, PartView, StaffView } from "@too-loud/notation-adapter";
import { expect, test, vi } from "vitest";
import { checkBarDuration } from "../src/editor/bar-duration.ts";
import type { Page, PageRequest } from "../src/session/protocol.ts";

const whole = { base: "whole", dots: 0, tuplet: null } as const;
const quarter = { base: "quarter", dots: 0, tuplet: null } as const;
const space: Cell = { kind: "space", onset: "0", value: whole };
const rest = (event: string): Cell => ({ kind: "rest", event, onset: "0", value: whole });

const measures = Array.from({ length: 19 }, (_, index) => ({
  number: index + 1,
  measure: `measure-${index + 1}`,
  meter: { beats: 4, unit: 4 },
}));

interface Slot {
  readonly bar: number;
  readonly staff: string;
  readonly voice: number;
  readonly event: string;
}

type Music = (slot: Slot) => readonly Cell[];

function projection(first: number, count: number, music: Music): Page {
  const heads = measures.slice(first - 1, first + count - 1).map((head) => ({ ...head }));
  function staff(name: string, voices: number[]): StaffView {
    return {
      staff: name,
      bars: heads.map(({ measure, number }) => ({
        measure,
        clef: "treble",
        writtenKey: 0,
        ladder: [],
        voices: voices.map((voice) => {
          const cells = music({ bar: number, staff: name, voice, event: `${measure}-${name}-${voice}` });
          return { voice, cells, cellCount: cells.length, hasGap: cells.some(({ kind }) => kind === "space") };
        }),
      })),
    };
  }
  const parts: PartView[] = [
    { part: "one", instrument: { kind: "pitched" }, staves: [staff("solo", [1])] },
    { part: "two", instrument: { kind: "pitched" }, staves: [staff("upper", [1]), staff("lower", [1, 5, 2])] },
  ];
  return {
    score: { measures: heads, session: "open", revision: "7", measureCount: measures.length, parts },
    staff: "solo",
    voice: 1,
    caret: 0,
    stops: [],
    lastOperation: null,
    canUndo: false,
    canRedo: false,
  };
}

const written: Music = ({ event }) => [rest(event)];
const portFor = (music: Music, change: (page: Page) => Page = (page) => page) => ({
  read: vi.fn(async (_session: string, { first, count }: PageRequest) => change(projection(first, count, music))),
});
const signal = () => new AbortController().signal;

test("written rests fill every voice, with an exact final read and no caret", async () => {
  const port = portFor(written);
  await expect(checkBarDuration(port, projection(4, 16, written), signal())).resolves.toEqual({ kind: "full" });
  expect(port.read.mock.calls).toEqual([
    ["open", { first: 1, count: 16, step: quarter, staff: "solo", voice: 1, caret: null }],
    ["open", { first: 17, count: 3, step: quarter, staff: "solo", voice: 1, caret: null }],
  ]);
});

test("an unwritten voice beyond sixteen bars wins in bar, track, staff, and projected voice order", async () => {
  const music: Music = ({ bar, staff, voice, event }) => {
    if ((bar === 18 && staff === "lower" && voice !== 1) || bar === 19) return [space];
    return [rest(event)];
  };
  const port = portFor(music);
  await expect(checkBarDuration(port, projection(1, 16, music), signal())).resolves.toEqual({
    kind: "incomplete",
    bar: 18,
    track: 2,
    staff: 2,
    voice: 5,
  });
});

test("the first incomplete bar takes precedence over an earlier track in a later bar", async () => {
  const music: Music = ({ bar, staff, event }) => {
    if (bar === 3 && staff === "solo") return [space];
    const writtenQuarter: Cell = { ...rest(event), value: quarter };
    if (bar === 2 && staff !== "solo") return [writtenQuarter, { ...space, onset: "1" }];
    return [rest(event)];
  };
  const port = portFor(music);
  await expect(checkBarDuration(port, projection(1, 16, music), signal())).resolves.toEqual({
    kind: "incomplete",
    bar: 2,
    track: 2,
    staff: 1,
    voice: 1,
  });
  expect(port.read).toHaveBeenCalledTimes(1);
});

function required<T>(value: T | undefined): T {
  if (value === undefined) throw new Error("Missing fixture entry");
  return value;
}

const firstBar = (page: Page) => required(page.score.parts[0]?.staves[0]?.bars[0]);
const firstVoice = (page: Page) => required(firstBar(page).voices[0]);

test.each<[string, (page: Page) => void]>([
  ["session", (page) => Object.assign(page.score, { session: "other" })],
  ["revision", (page) => Object.assign(page.score, { revision: "8" })],
  ["count", (page) => Object.assign(page.score, { measureCount: 18 })],
  ["range", (page) => Object.assign(required(page.score.measures[0]), { number: 16 })],
  ["duplicate measure identity", (page) => Object.assign(required(page.score.measures[0]), { measure: "measure-1" })],
  ["missing measure", (page) => Object.assign(page.score, { measures: page.score.measures.slice(0, -1) })],
  ["missing part", (page) => Object.assign(page.score, { parts: page.score.parts.slice(0, -1) })],
  ["part order", (page) => Object.assign(page.score, { parts: [...page.score.parts].reverse() })],
  [
    "staff order",
    (page) => {
      const part = required(page.score.parts[1]);
      Object.assign(part, { staves: [...part.staves].reverse() });
    },
  ],
  ["bar identity", (page) => Object.assign(firstBar(page), { measure: "other" })],
  [
    "voice order",
    (page) => {
      const bar = required(page.score.parts[1]?.staves[1]?.bars[0]);
      Object.assign(bar, { voices: [...bar.voices].reverse() });
    },
  ],
  ["missing cells", (page) => Object.assign(firstVoice(page), { cells: [] })],
  ["unknown cell kind", (page) => Object.assign(required(firstVoice(page).cells[0]), { kind: "unknown" })],
])("the final window cannot report full with a wrong %s", async (_name, corrupt) => {
  const port = portFor(written, (page) => {
    if (page.score.measures[0]?.number === 17) corrupt(page);
    return page;
  });
  await expect(checkBarDuration(port, projection(1, 16, written), signal())).rejects.toThrow("does not match");
  expect(port.read).toHaveBeenCalledTimes(2);
});

test("the same bar cannot be full in a read when the editing projection shows a space", async () => {
  const empty: Music = () => [space];
  await expect(checkBarDuration(portFor(written), projection(1, 16, empty), signal())).rejects.toThrow(
    "does not match",
  );
});

test("an unavailable page cannot complete the check", async () => {
  const port = { read: vi.fn().mockRejectedValue(new Error("No session")) };
  await expect(checkBarDuration(port, projection(1, 16, written), signal())).rejects.toThrow("No session");
});

test("an aborted scan discards the delayed answer and requests no further page", async () => {
  let resolve = (_page: Page) => {};
  const delayed = new Promise<Page>((done) => {
    resolve = done;
  });
  const port = { read: vi.fn(() => delayed) };
  const abort = new AbortController();
  const checking = checkBarDuration(port, projection(1, 16, written), abort.signal);
  expect(port.read).toHaveBeenCalledTimes(1);
  abort.abort();
  resolve(projection(1, 16, written));
  await expect(checking).rejects.toMatchObject({ name: "AbortError" });
  expect(port.read).toHaveBeenCalledTimes(1);
});

const quarterRemainder: Music = ({ bar, staff, voice, event }) =>
  bar === 17 && staff === "solo" && voice === 1
    ? [
        { ...rest(event), value: quarter },
        ...["1", "2", "3"].map((onset): Cell => ({ kind: "space", onset, value: quarter })),
      ]
    : [rest(event)];

test.each([
  ["trailing spaces", 1, 3],
  ["middle space", 2, 1],
] as const)("an offscreen voice with missing %s cannot be checked", async (_name, from, count) => {
  const port = portFor(quarterRemainder, (page) => {
    if (page.score.measures[0]?.number !== 17) return page;
    const voice = firstVoice(page);
    const cells = [...voice.cells];
    cells.splice(from, count);
    Object.assign(voice, { cells });
    return page;
  });
  await expect(checkBarDuration(port, projection(1, 16, quarterRemainder), signal())).rejects.toThrow("does not match");
  expect(port.read).toHaveBeenCalledTimes(2);
});

test("an authentic quarter rest followed by spaces reports the incomplete offscreen bar", async () => {
  const port = portFor(quarterRemainder);
  await expect(checkBarDuration(port, projection(1, 16, quarterRemainder), signal())).resolves.toEqual({
    kind: "incomplete",
    bar: 17,
    track: 1,
    staff: 1,
    voice: 1,
  });
});

test.each<[string, Music, (voice: ReturnType<typeof firstVoice>) => void]>([
  ["no projected count", written, (voice) => Reflect.deleteProperty(voice, "cellCount")],
  ["a fraction for the projected count", written, (voice) => Object.assign(voice, { cellCount: 1.5 })],
  ["no gap result", written, (voice) => Reflect.deleteProperty(voice, "hasGap")],
  ["a non-boolean gap result", written, (voice) => Object.assign(voice, { hasGap: "false" })],
  ["a gap result without spaces", written, (voice) => Object.assign(voice, { hasGap: true })],
  ["spaces despite a no-gap result", quarterRemainder, (voice) => Object.assign(voice, { hasGap: false })],
])("the checker rejects %s", async (_name, music, corrupt) => {
  const port = portFor(music, (page) => {
    if (page.score.measures[0]?.number === 17) corrupt(firstVoice(page));
    return page;
  });
  await expect(checkBarDuration(port, projection(1, 16, music), signal())).rejects.toThrow("does not match");
});

test("a rest at a 20-digit denominator preserves the real gap result", async () => {
  const music: Music = ({ bar, staff, event }) =>
    bar === 17 && staff === "solo"
      ? [
          { ...space, value: { base: "hundredTwentyEighth", dots: 0, tuplet: null } },
          { ...rest(event), onset: "1/16000000000000000000", value: { base: "eighth", dots: 0, tuplet: null } },
          { ...space, onset: "8000000000000000001/16000000000000000000" },
        ]
      : [rest(event)];
  const source = projection(1, 16, music);
  await expect(checkBarDuration(portFor(music), source, signal())).resolves.toEqual({
    kind: "incomplete",
    bar: 17,
    track: 1,
    staff: 1,
    voice: 1,
  });
  const port = portFor(music, (page) => {
    if (page.score.measures[0]?.number === 17) {
      Object.assign(required(firstVoice(page).cells[1]), { onset: "1/160000000000000000000" });
    }
    return page;
  });
  await expect(checkBarDuration(port, source, signal())).rejects.toThrow("does not match");
});
