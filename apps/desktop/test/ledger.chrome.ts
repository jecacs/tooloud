import { afterAll, beforeAll, expect, test } from "vitest";
import type { Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk.end());

/** The notes of one bar, by their onset, as Rust has them. */
const notesOf = ({ page }: Submitted, bar: number, staff = 0) =>
  page.score.parts[0]?.staves[staff]?.bars[bar - 1]?.voices[0]?.cells.flatMap((cell) =>
    cell.kind === "notes" ? cell.notes.map(({ midi, stop }) => ({ onset: cell.onset, midi, stop })) : [],
  );

/** The height of the lowest gray line above a point, which is string 6 of the system before. */
const lastStringAbove = (window: Window, y: number) =>
  window.page.evaluate((y) => {
    const lines = [...document.querySelectorAll('.drawing rect[fill="#A5A5A5"]')].map((line) => {
      const { top, height } = line.getBoundingClientRect();
      return top + height / 2;
    });
    return Math.max(...lines.filter((line) => line < y - 1));
  }, y);

test.concurrent.each([
  { zoom: "60 %", steps: -2 },
  { zoom: "100 %", steps: 0 },
  { zoom: "200 %", steps: 3 },
])(
  "the height of a D7 belongs to its staff at $zoom, and the string above it to the other system",
  async ({ zoom, steps }) => {
    const window = await desk.open({ width: 760, height: 1000 });
    const { zoomIn, zoomOut, lastBar, undo, redo } = window.shortcuts;
    await window.press(...Array(Math.abs(steps)).fill(steps > 0 ? zoomIn : zoomOut));
    expect(await window.size()).toBe(zoom);
    // Fret 22 of string 1 in the last bar, below another system.
    await window.press(lastBar, "2");
    expect(notesOf(await window.change("2"), 8)).toEqual([{ onset: "0", midi: 86, stop: { string: 1, fret: 22 } }]);
    const [head] = await window.heads();
    if (!head) throw new Error("there is no head");
    await window.press("ArrowRight");
    const [beat2] = await window.marks("guide");
    await window.press("ArrowRight");
    const [beat3] = await window.marks("guide");
    if (!beat2 || !beat3) throw new Error("the caret is missing");
    // There is something above to hit by mistake.
    const above = await lastStringAbove(window, head.y);
    expect(head.y - above).toBeGreaterThan(0);

    // The head itself, and the same height on the next beat.
    await window.click(head);
    expect(await window.text()).toBe("Bar 8, beat 1, at D7: D7, sounds D6, string 1 fret 22, quarter");
    await window.click({ x: beat2.x, y: head.y });
    expect(await window.text()).toBe("Bar 8, beat 2, at D7: empty");
    // A place lower is half a head lower.
    const [caret] = await window.marks("caret");
    await window.press("ArrowDown");
    const [lower] = await window.marks("caret");
    if (!caret || !lower) throw new Error("the caret is missing");
    expect(caret.y).toBeCloseTo(head.y, 0);
    await window.click({ x: beat3.x, y: lower.y });
    expect(await window.text()).toBe("Bar 8, beat 3, at C7: empty");

    // What is written there arrives there.
    await window.click({ x: beat2.x, y: head.y });
    const written = await window.change("Enter");
    expect(written.page.score.revision).toBe("2");
    const both = ["0", "1"].map((onset) => ({ onset, midi: 86, stop: { string: 1, fret: 22 } }));
    expect(notesOf(written, 8)).toEqual(both);
    expect(notesOf(await window.change(undo), 8)).toEqual(both.slice(0, 1));
    const again = await window.change(redo);
    expect(again.page.score.revision).toBe("4");
    expect(notesOf(again, 8)).toEqual(both);

    // The string above still belongs to the system before.
    await window.click({ x: beat2.x, y: above });
    expect(await window.text()).toMatch(/^Bar [1-7], beat .+, string 6: empty$/);
    expect(window.complaints).toEqual([]);
  },
);

test.concurrent("the height of a low note belongs to its own hand of a piano, although the other staff is nearer", async () => {
  const window = await desk.open();
  await window.choose("piano");
  const { nextBar, undo, redo } = window.shortcuts;
  // The third bar is empty in both hands. A3 lies under the second ledger line of the right one.
  await window.press(nextBar, nextBar, "a", ...Array(14).fill("ArrowDown"), "Enter");
  expect(await window.text()).toBe("Bar 3, beat 1, at A3: A3, sounds A3, quarter");
  const [selected] = await window.marks("selection");
  const [caret] = await window.marks("caret");
  await window.press("ArrowRight");
  const [beat2] = await window.marks("guide");
  if (!selected || !caret || !beat2) throw new Error("a mark is missing");
  // The caret stands on the painted head.
  const head = (await window.heads()).find(({ x, y }) => Math.hypot(x - selected.x, y - selected.y) < 2);
  expect(head?.y).toBeCloseTo(caret.y, 0);

  await window.click({ x: beat2.x, y: caret.y });
  expect(await window.text()).toBe("Bar 3, beat 2, at A3: empty");
  const [first, second] = ["0", "1"].map((onset) => ({ onset, midi: 57, stop: null }));
  const written = await window.change("Enter");
  expect([0, 1].map((staff) => notesOf(written, 3, staff))).toEqual([[first, second], []]);
  expect(notesOf(await window.change(undo), 3)).toEqual([first]);
  expect(notesOf(await window.change(redo), 3)).toEqual([first, second]);
  expect(window.complaints).toEqual([]);
});
