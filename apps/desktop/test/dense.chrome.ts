import { afterAll, beforeAll, expect, test } from "vitest";
import type { Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk.end());

const roomOf = (window: Window) => window.page.locator(".drawing").evaluate((drawing) => drawing.clientWidth);

/** Gives the drawing an exact width, whatever the browser takes for its scroll bar. */
async function giveRoom(window: Window, room: number): Promise<void> {
  const size = window.page.viewportSize();
  if (!size) throw new Error("the page has no size");
  await window.page.setViewportSize({ ...size, width: size.width + room - (await roomOf(window)) });
  await window.settle();
  expect(await roomOf(window)).toBe(room);
}

/** Opens a blank guitar at 200% with a step of a 32nd. */
async function openNarrow(room: number) {
  const window = await desk.open({ width: 720 });
  await giveRoom(window, room);
  const { zoomIn } = window.shortcuts;
  await window.press("-", "-", "-", zoomIn, zoomIn, zoomIn);
  return window;
}

/** Fills bar 1 with sixteen 32nds on string 1, each followed by an empty 32nd. */
async function openAlternating(fret: string, room: number) {
  const window = await openNarrow(room);
  const step = [...fret, "ArrowRight", "ArrowRight"];
  await window.press(...Array.from({ length: 15 }, () => step).flat());
  return { window, filled: await window.change(...fret) };
}

const sheetOf = (window: Window) =>
  window.page.locator(".sheet").evaluate((sheet) => {
    const { left, right } = sheet.getBoundingClientRect();
    return { left, right, scrolled: sheet.scrollLeft };
  });

/** Tells whether the TAB clef of a bar is in sight. At 200% every bar begins a line of its own here. */
async function clefInSight(window: Window, bar: number): Promise<boolean> {
  const { left, right } = await sheetOf(window);
  const clef = (await window.tabClefs())[bar - 1];
  return clef !== undefined && clef.x - clef.width / 2 >= left && clef.x + clef.width / 2 <= right;
}

/** The notes of bar 1 as Rust has them. */
const notesOf = ({ page }: Submitted) => {
  const cells = page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells ?? [];
  return cells.flatMap((cell) => (cell.kind === "notes" ? [cell] : []));
};

test.concurrent("a note entered between two 32nds at fret 12 changes neither of them", async () => {
  const { window, filled } = await openAlternating("12", 641);
  const before = notesOf(filled);
  expect(filled.page.score.revision).toBe("16");
  const onsets = "0 1/4 1/2 3/4 1 5/4 3/2 7/4 2 9/4 5/2 11/4 3 13/4 7/2 15/4".split(" ");
  expect(before.map(({ onset }) => onset)).toEqual(onsets);
  expect(before.flatMap(({ notes }) => notes.map(({ midi }) => midi))).toEqual(Array.from({ length: 16 }, () => 76));

  const gap = "Bar 1, beat 1 1/8, string 1: empty";
  await window.press("Home", "ArrowRight");
  expect(await window.text()).toBe(gap);
  await window.click((await window.marks("caret"))[0]);
  expect(await window.text()).toBe(gap);

  const inserted = await window.change("7");
  const after = notesOf(inserted);
  const [added] = after.filter(({ onset }) => onset === "1/8");
  expect(added).toMatchObject({
    value: { base: "thirtySecond", dots: 0, tuplet: null },
    notes: [
      {
        written: { step: "B", alteration: 0, octave: 5 },
        sounding: { step: "B", alteration: 0, octave: 4 },
        midi: 71,
        stop: { string: 1, fret: 7 },
        diagnostics: [],
      },
    ],
  });
  expect(inserted.reply).toMatchObject({
    result: "done",
    revision: "17",
    change: { kind: "edited", events: [added?.event], notes: [added?.notes[0]?.note] },
  });
  expect(after.filter((event) => event !== added)).toEqual(before);
  const [before12, seven, after12] = await window.frets();
  expect([before12, seven, after12].map((ink) => ink?.text)).toEqual(["12", "7", "12"]);
  // The caret frames the new number and touches neither of its neighbors.
  const [frame] = await window.boxes("caret");
  if (!before12 || !seven || !after12 || !frame) throw new Error("a number or the caret is missing");
  expect(frame.x + frame.width / 2).toBeCloseTo(seven.x, 0);
  expect(frame.x).toBeGreaterThan(before12.x + before12.width / 2);
  expect(frame.x + frame.width).toBeLessThan(after12.x - after12.width / 2);

  const undone = await window.change(window.shortcuts.undo);
  expect(undone.reply).toMatchObject({ result: "done", revision: "18", change: { kind: "undone" } });
  expect(notesOf(undone)).toEqual(before);
  expect(await window.text()).toBe(gap);
  const redone = await window.change(window.shortcuts.redo);
  expect(redone.reply).toMatchObject({ result: "done", revision: "19", change: { kind: "redone" } });
  expect(notesOf(redone)).toEqual(after);
  expect(await window.text()).toBe("Bar 1, beat 1 1/8, string 1: B5, sounds B4, string 1 fret 7, thirty-second");
  expect(window.complaints).toEqual([]);
});

/** Clicks into every gap of bar 1 beside the note before it, and compares the drawn numbers. */
async function clickEveryGap(window: Window, moved: string): Promise<void> {
  await window.press(window.shortcuts.firstBar);
  for (let index = 0; index < 16; index += 1) {
    const note = await window.text();
    await window.press("ArrowRight");
    const gap = await window.text();
    expect(gap, moved).toMatch(/^Bar 1, beat \d.*, string 1: empty$/);
    const [caret] = await window.marks("caret");
    const frets = await window.frets();
    const [before, after] = [frets[index], frets[index + 1]];
    if (!caret || !before) throw new Error(`gap ${index} has no caret or no number before it`);
    // The digits leave the gap free, and so do those of the next number.
    expect(before.x + before.width / 2, `${gap} ${moved}`).toBeLessThan(caret.x);
    if (after) expect(after.x - after.width / 2, `${gap} ${moved}`).toBeGreaterThan(caret.x);

    await window.press("ArrowLeft");
    expect(await window.text(), moved).toBe(note);
    // Going back may have scrolled the bar.
    const now = (await window.frets())[index];
    await window.click(now && { x: now.x + caret.x - before.x, y: now.y });
    expect(await window.text(), moved).toBe(gap);
    await window.press("ArrowRight");
  }
}

test.concurrent.each([
  ["0", 641],
  ["12", 641],
  ["12", 656],
] as const)("every gap between 32nds at fret %s takes a click in a room of %s points", async (fret, room) => {
  const { window } = await openAlternating(fret, room);
  await clickEveryGap(window, "in a narrow window");
  expect(await roomOf(window)).toBe(room);
  await giveRoom(window, 1300);
  await clickEveryGap(window, "in a wide window");
  await giveRoom(window, room);
  await clickEveryGap(window, "in a narrow window again");
  expect(window.complaints).toEqual([]);
});

test.concurrent("a bar wider than the window scrolls inside of the score, and the other bars stay in it", async ({
  expect,
}) => {
  const { window } = await openAlternating("12", 641);
  const last = "Bar 1, beat 4 3/4, string 1: E6, sounds E5, string 1 fret 12, thirty-second";
  expect(await window.text()).toBe(last);
  expect(await window.caretInSight()).toBe(true);
  expect((await sheetOf(window)).scrolled).toBeGreaterThan(300);
  expect(await window.drawingWidth()).toBeGreaterThan(641);

  // The first beat comes back with the clef before it.
  expect(await clefInSight(window, 1)).toBe(false);
  await window.press("Home");
  expect(await window.text()).toMatch(/^Bar 1, beat 1, string 1: E6/);
  expect(await window.caretInSight()).toBe(true);
  expect(await clefInSight(window, 1)).toBe(true);
  await window.press("End");
  expect(await window.text()).toBe("Bar 1, beat 4 7/8, string 1: empty");
  expect(await window.caretInSight()).toBe(true);

  // Without the keyboard: the wheel leads to the end of the bar as well, and a click finds its last note.
  await window.press("Home");
  await window.page.mouse.move(300, 300);
  await expect
    .poll(async () => {
      await window.page.mouse.wheel(400, 0);
      return (await window.frets()).at(-1)?.x;
    })
    .toBeLessThan(680);
  await window.click((await window.frets()).at(-1));
  expect(await window.text()).toBe(last);

  // A message stands beside the note it speaks of, and both are in sight.
  await window.press("2", "3");
  expect(await window.message()).toBe("There is no fret 23. The highest fret is 22.");
  expect(await window.caretInSight()).toBe(true);
  const [caret] = await window.marks("caret");
  const box = await window.page.locator(".message").boundingBox();
  if (!caret || !box) throw new Error("the caret or its message is missing");
  expect(box.x).toBeLessThan(caret.x);
  expect(box.x + box.width).toBeGreaterThan(caret.x);
  await window.press("Escape");

  // The next bar fits, so the whole of it returns.
  await window.press(window.shortcuts.nextBar);
  expect(await window.text()).toBe("Bar 2, beat 1, string 1: empty");
  expect(await clefInSight(window, 2)).toBe(true);
  expect(window.complaints).toEqual([]);
});

test.concurrent.each([
  { before: "an ordinary", open: () => openNarrow(641) },
  { before: "a dense", open: async () => (await openAlternating("12", 641)).window },
])("a message in a bar that fits moves nothing sideways after $before bar", async ({ open }) => {
  const window = await open();
  await window.press(window.shortcuts.nextBar, "End");
  expect(await roomOf(window)).toBe(641);
  const { scrolled } = await sheetOf(window);
  const expectInSight = async (step: string) => {
    expect(await window.text(), step).toBe("Bar 2, beat 4 7/8, string 1: empty");
    expect((await sheetOf(window)).scrolled, step).toBe(scrolled);
    expect(await clefInSight(window, 2), step).toBe(true);
    expect(await window.caretInSight(), step).toBe(true);
  };
  await expectInSight("before the message");
  await window.press("2", "3");
  expect(await window.message()).toBe("There is no fret 23. The highest fret is 22.");
  await expectInSight("beside the message");
  const [message] = await window.boxes("message");
  const { left, right } = await sheetOf(window);
  expect(message?.x).toBeGreaterThanOrEqual(left);
  expect((message?.x ?? 0) + (message?.width ?? Number.NaN)).toBeLessThanOrEqual(right);
  await window.press("Escape");
  expect(await window.boxes("message")).toEqual([]);
  await expectInSight("after the message");
  expect(window.complaints).toEqual([]);
});
