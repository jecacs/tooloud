import { afterAll, beforeAll, expect, test } from "vitest";
import type { Submitted } from "../src/session/protocol.ts";
import { Desk, type Ink, type Point, type Window } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk.end());

/** The chord on the first beat as Rust has it. */
const chordOf = ({ page }: Submitted) => {
  const cell = page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
  if (cell?.kind !== "notes") throw new Error("there is no chord on the first beat");
  return cell;
};

const FINDING = "One string cannot sound two notes at once.";

/** Writes E5 and B4 as one quarter chord and moves E5 to the string of B4. */
async function openConflict() {
  const window = await desk.open();
  await window.press("0", "ArrowDown", "0", "ArrowUp");
  const made = await window.change("Alt+ArrowDown");
  const [e, b] = chordOf(made).notes;
  if (!e || !b) throw new Error("the chord has lost a note");
  return { window, made, e, b };
}

/** Finds the painted signs of both notes. The staff has E5 above B4. */
async function signsOf(window: Window): Promise<{ heads: Ink[]; numbers: Map<string, Ink> }> {
  const [heads, frets] = [await window.heads(), await window.frets()];
  return { heads, numbers: new Map(frets.map((ink) => [ink.text, ink])) };
}

const apart = (a: Point | undefined, b: Point | undefined) =>
  a && b ? Math.hypot(a.x - b.x, a.y - b.y) : Number.POSITIVE_INFINITY;

test.concurrent("two notes on one string can be read, and each one is picked by its head and by its number", async () => {
  const { window, made, e, b } = await openConflict();
  expect(made.page.score.revision).toBe("3");
  expect(chordOf(made)).toMatchObject({ onset: "0", value: { base: "quarter", dots: 0, tuplet: null } });
  expect([e, b]).toMatchObject([
    { written: { step: "E", octave: 5 }, sounding: { step: "E", octave: 4 }, midi: 64, stop: { string: 2, fret: 5 } },
    { written: { step: "B", octave: 4 }, sounding: { step: "B", octave: 3 }, midi: 59, stop: { string: 2, fret: 0 } },
  ]);
  expect([e, b].map(({ diagnostics }) => diagnostics)).toEqual([[FINDING], [FINDING]]);

  const submitted: unknown[] = [];
  window.page.on("request", (request) => {
    if (request.postDataJSON()?.call === "submit") submitted.push(request.postDataJSON());
  });
  const { zoomIn, zoomOut } = window.shortcuts;
  // As it opens, then as small and as large as it gets.
  for (const [size, ...zoom] of [["100 %"], ["60 %", zoomOut, zoomOut], ["200 %", ...Array(5).fill(zoomIn)]]) {
    await window.press(...zoom);
    expect(await window.size()).toBe(size);
    const { heads, numbers } = await signsOf(window);
    expect([heads.length, numbers.size]).toEqual([2, 2]);
    const [five, zero] = [numbers.get("5"), numbers.get("0")];
    const [upper, lower] = heads;
    if (!five || !zero || !upper || !lower) throw new Error("a sign is missing");
    expect(five.y).toBeCloseTo(zero.y);
    // There is at least a third of a digit between them.
    expect(Math.abs(five.x - zero.x)).toBeGreaterThan((4 / 3) * Math.max(five.width, zero.width));

    const [high, low] = [
      { head: upper, number: five, text: "E5, sounds E4, string 2 fret 5, quarter" },
      { head: lower, number: zero, text: "B4, sounds B3, string 2 fret 0, quarter" },
    ];
    for (const { sign, own, other, place } of [
      { sign: high.number, own: high, other: low, place: "string 2" },
      { sign: low.number, own: low, other: high, place: "string 2" },
      { sign: high.head, own: high, other: low, place: "at E5" },
      { sign: low.head, own: low, other: high, place: "at B4" },
    ]) {
      await window.press("ArrowRight");
      expect(await window.text()).toMatch(/^Bar 1, beat 2, .+: empty$/);
      expect(await window.marks("selection")).toEqual([]);
      await window.click(sign);
      expect(await window.text()).toBe(`Bar 1, beat 1, ${place}: ${own.text}`);
      // The marks lie on both signs of this note and on none of the other.
      const marks = await window.marks("selection");
      expect(marks).toHaveLength(2);
      for (const mark of marks) {
        expect(Math.min(apart(mark, own.head), apart(mark, own.number))).toBeLessThan(3);
        expect(Math.min(apart(mark, other.head), apart(mark, other.number))).toBeGreaterThan(5);
      }
      const [caret] = await window.marks("caret");
      expect(apart(caret, sign)).toBeLessThan(3);
      if (sign === own.number) {
        // The caret frames this number and leaves the other one alone.
        const [frame] = await window.boxes("caret");
        const reach = (frame?.width ?? 0) / 2;
        expect(reach).toBeGreaterThan(sign.width / 2);
        expect(reach).toBeLessThan(Math.abs(five.x - zero.x) / 2);
      }
    }
    // Both stay marked, each in both views and each on its own.
    const warnings = await window.boxes("warning");
    expect(warnings).toHaveLength(4);
    for (const sign of [five, zero]) {
      const around = warnings.filter(
        ({ x, y, width, height }) => sign.x > x && sign.x < x + width && sign.y > y && sign.y < y + height,
      );
      expect(around).toHaveLength(1);
    }
  }
  expect(await window.page.locator(".finding").innerText()).toBe(FINDING);
  // Nothing of this was an edit.
  expect(submitted).toEqual([]);
  expect(window.complaints).toEqual([]);
});

test.concurrent("a fret typed for one of two notes on a string changes only that one", async () => {
  const { window, made, e, b } = await openConflict();
  const { event } = chordOf(made);
  await window.press("ArrowRight");
  await window.click((await signsOf(window)).numbers.get("0"));
  const typed = await window.change("7");
  expect(typed.reply).toMatchObject({ result: "done", revision: "4" });
  expect(chordOf(typed)).toMatchObject({
    event,
    notes: [
      e,
      {
        note: b.note,
        written: { step: "F", alteration: 1, octave: 5 },
        sounding: { step: "F", alteration: 1, octave: 4 },
        midi: 66,
        stop: { string: 2, fret: 7 },
        diagnostics: [FINDING],
      },
    ],
  });
  expect(await window.text()).toBe("Bar 1, beat 1, string 2: F♯5, sounds F♯4, string 2 fret 7, quarter");
  expect([...(await signsOf(window)).numbers.keys()].sort()).toEqual(["5", "7"]);

  const undone = await window.change(window.shortcuts.undo);
  expect(undone.reply).toMatchObject({ result: "done", revision: "5", change: { kind: "undone" } });
  expect(chordOf(undone)).toEqual(chordOf(made));
  expect(await window.text()).toBe("Bar 1, beat 1, string 2: B4, sounds B3, string 2 fret 0, quarter");
  const redone = await window.change(window.shortcuts.redo);
  expect(redone.reply).toMatchObject({ result: "done", revision: "6", change: { kind: "redone" } });
  expect(chordOf(redone)).toEqual(chordOf(typed));

  // The other three signs lead to the edit of their own note as well.
  await window.change(window.shortcuts.undo);
  for (const [sign, note] of [
    [async () => (await signsOf(window)).numbers.get("5"), e],
    [async () => (await window.heads())[0], e],
    [async () => (await window.heads())[1], b],
  ] as const) {
    await window.press("ArrowRight");
    await window.click(await sign());
    const changed = await window.change("9");
    const others = [e, b].filter((other) => other !== note);
    expect(chordOf(changed).notes.filter((other) => other.note !== note.note)).toEqual(others);
    expect(chordOf(changed).notes.find((own) => own.note === note.note)?.stop).toEqual({ string: 2, fret: 9 });
    expect(chordOf(await window.change(window.shortcuts.undo))).toEqual(chordOf(made));
  }
  expect(window.complaints).toEqual([]);
});

test.concurrent("a click beside two numbers on one string means the nearer one", async () => {
  const { window } = await openConflict();
  const { numbers } = await signsOf(window);
  const [left, right] = [...numbers.values()].sort((a, b) => a.x - b.x);
  if (!left || !right) throw new Error("a number is missing");
  const [from, to] = [left.x + left.width / 2, right.x - right.width / 2];
  const between = (share: number) => ({ x: from + share * (to - from), y: left.y });
  for (const [at, number] of [
    [between(0.35), left],
    [between(0.65), right],
    [{ x: left.x - left.width / 2 - 4, y: left.y }, left],
    [{ x: right.x + right.width / 2 + 4, y: right.y }, right],
  ] as const) {
    await window.press("ArrowRight");
    await window.click(at);
    expect(await window.text()).toContain(`string 2 fret ${number.text}, quarter`);
  }
  expect(window.complaints).toEqual([]);
});

test.concurrent("a click beside the chord on the staff picks the tone nearest in height", async () => {
  const { window } = await openConflict();
  const [e, b] = await window.heads();
  if (!e || !b) throw new Error("a head is missing");
  const step = (b.y - e.y) / 3;
  for (const [y, tone] of [
    [e.y - 2 * step, "at E5: E5"],
    [b.y + 2 * step, "at B4: B4"],
  ] as const) {
    for (const x of [e.x, e.x + 2 * e.width]) {
      await window.press("ArrowRight");
      await window.click({ x, y });
      expect(await window.text()).toContain(`Bar 1, beat 1, ${tone},`);
    }
  }
  expect(window.complaints).toEqual([]);
});

test.concurrent("undoing the move to one string takes the warning away, and redoing it brings it back", async () => {
  const { window, made, e, b } = await openConflict();
  const apartAgain = await window.change(window.shortcuts.undo);
  expect(apartAgain.reply).toMatchObject({ result: "done", revision: "4", change: { kind: "undone" } });
  expect(chordOf(apartAgain).notes).toMatchObject([
    { note: e.note, midi: 64, stop: { string: 1, fret: 0 }, diagnostics: [] },
    { note: b.note, midi: 59, stop: { string: 2, fret: 0 }, diagnostics: [] },
  ]);
  expect(await window.boxes("warning")).toEqual([]);
  expect(await window.page.locator(".finding").count()).toBe(0);
  // Without a conflict both numbers stand on their beat again, and the caret has its usual size.
  const [upper, lower] = await window.frets();
  expect(upper?.x).toBeCloseTo(lower?.x ?? 0);
  const [onNumber] = await window.boxes("caret");
  await window.press("ArrowRight");
  const [onNothing] = await window.boxes("caret");
  expect(onNumber?.width).toBeCloseTo(onNothing?.width ?? 0);
  await window.press("ArrowLeft");

  const again = await window.change(window.shortcuts.redo);
  expect(again.reply).toMatchObject({ result: "done", revision: "5", change: { kind: "redone" } });
  expect(chordOf(again)).toEqual(chordOf(made));
  expect(await window.boxes("warning")).toHaveLength(4);
  expect(await window.page.locator(".finding").innerText()).toBe(FINDING);
  expect(window.complaints).toEqual([]);
});
