import { afterAll, beforeAll, expect, test } from "vitest";
import type { Submitted } from "../src/session/protocol.ts";
import { Desk, type Point, panes, type Window } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const NO_FRET_23 = "There is no fret 23. The highest fret is 22.";

/** Gives the drawing an exact width across pane breakpoints and scrollbar changes. */
async function giveRoom(window: Window, room: number): Promise<void> {
  const measured: number[] = [];
  for (let correction = 0; correction < 5; correction += 1) {
    for (const pane of ["Editing palette", "Inspector"] as const) {
      if (await window.page.locator(panes[pane]).isVisible()) {
        await window.togglePane(pane);
        expect(await window.page.locator(panes[pane]).count()).toBe(0);
      }
    }
    const actual = await window.drawingRoom();
    measured.push(actual);
    if (actual === room) break;
    const size = window.page.viewportSize();
    if (!size) throw new Error("the page has no size");
    await window.page.setViewportSize({ ...size, width: size.width + room - actual });
    await window.settle();
  }
  expect(await window.drawingRoom(), `drawing room after measurements ${measured.join(", ")}`).toBe(room);
}

/** Opens a blank guitar, or another score, at 200% with a step of a 32nd. */
async function openNarrow(room: number, score = "guitar") {
  const window = await desk.open({ width: 720 });
  await window.choose(score);
  await giveRoom(window, room);
  const { zoomIn } = window.shortcuts;
  await window.press("-", "-", "-", zoomIn, zoomIn, zoomIn);
  expect(await window.size()).toBe("200 %");
  return window;
}

/** Fills bar 1 with sixteen 32nds on string 1, each followed by an empty 32nd. */
async function openAlternating(fret: string, room: number) {
  const window = await openNarrow(room);
  const step = [...fret, "ArrowRight", "ArrowRight"];
  await window.press(...Array.from({ length: 15 }, () => step).flat());
  return { window, filled: await window.change(...fret) };
}

const scrolled = (window: Window) => window.page.locator(".sheet").evaluate((sheet) => sheet.scrollLeft);

/** Points the wheel at the visible paper, clear of the window controls. */
async function wheelOnSheet(window: Window): Promise<void> {
  const sheet = await window.sheetClient();
  const point = { x: sheet.x + sheet.width / 2, y: sheet.y + sheet.height / 2 };
  expect(
    await window.page.evaluate(({ x, y }) => Boolean(document.elementFromPoint(x, y)?.closest(".sheet")), point),
  ).toBe(true);
  await window.page.mouse.move(point.x, point.y);
}

/** Tells whether the TAB clef on the line of the caret is in sight. */
async function clefInSight(window: Window): Promise<boolean> {
  const [caret] = await window.marks("caret");
  if (!caret) throw new Error("there is no caret");
  const away = (clef: Point) => Math.abs(clef.y - caret.y);
  const [clef] = (await window.tabClefs()).sort((one, other) => away(one) - away(other));
  const sheet = await window.sheetClient();
  return (
    clef !== undefined &&
    clef.x - clef.width / 2 >= sheet.x &&
    clef.x + clef.width / 2 <= sheet.x + sheet.width &&
    clef.y >= sheet.y &&
    clef.y <= sheet.y + sheet.height
  );
}

/** Tells whether all of a message is in sight, right below the caret. */
async function messageInSight(window: Window): Promise<boolean> {
  const [caret] = await window.marks("caret");
  const [message] = await window.boxes("message");
  if (!caret || !message) return false;
  const isBelow = message.y > caret.y && message.x < caret.x && message.x + message.width > caret.x;
  return isBelow && (await window.isInSight("message"));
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
  const [first, second] = before;
  const firstTone = first?.notes[0];
  const secondTone = second?.notes[0];
  const addedTone = added?.notes[0];
  if (!first || !firstTone || !secondTone || !addedTone) throw new Error("Missing written tones around the gap");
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
  expect(addedTone.transitionCandidate).toEqual({ note: secondTone.note, ascending: true });
  expect(inserted.reply).toMatchObject({
    result: "done",
    revision: "17",
    change: { kind: "edited", events: [added?.event], notes: [added?.notes[0]?.note] },
  });
  expect(after.filter((event) => event !== added)).toEqual([
    {
      ...first,
      notes: [
        { ...firstTone, transitionCandidate: { note: addedTone.note, ascending: false } },
        ...first.notes.slice(1),
      ],
    },
    ...before.slice(1),
  ]);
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
  expect(await window.drawingRoom()).toBe(room);
  await giveRoom(window, 1300);
  await clickEveryGap(window, "in a wide window");
  await giveRoom(window, room);
  await clickEveryGap(window, "in a narrow window again");
  expect(window.complaints).toEqual([]);
});

test.concurrent.each([
  { size: "100 %", width: 1360, steps: 0 },
  { size: "200 %", width: 720, steps: 3 },
])("every place of an empty beat takes a click up to the number after it at $size", async ({ size, width, steps }) => {
  const window = await desk.open({ width });
  const { zoomIn, firstBar, undo, redo } = window.shortcuts;
  await window.press(...Array(steps).fill(zoomIn), "ArrowRight");
  expect(await window.size()).toBe(size);
  const twelve = notesOf(await window.change("1", "2"));
  expect(twelve).toMatchObject([{ onset: "1", value: { base: "quarter" }, notes: [{ midi: 76 }] }]);
  await window.press(firstBar, "-", "-", "-");
  for (const eighth of ["1/8", "1/4", "3/8", "1/2", "5/8", "3/4", "7/8"]) {
    await window.press("ArrowRight");
    const place = `Bar 1, beat 1 ${eighth}, string 1: empty`;
    expect(await window.text()).toBe(place);
    const [caret] = await window.marks("caret");
    await window.press("ArrowLeft");
    await window.click(caret);
    expect(await window.text()).toBe(place);
  }
  // What is typed in the last place is a note of its own.
  const inserted = await window.change("7");
  expect(inserted.reply).toMatchObject({ result: "done", revision: "2" });
  const [seven, ...others] = notesOf(inserted);
  expect(seven).toMatchObject({ onset: "7/8", value: { base: "thirtySecond" }, notes: [{ midi: 71 }] });
  expect(others).toEqual(twelve);
  expect(notesOf(await window.change(undo))).toEqual(twelve);
  expect(notesOf(await window.change(redo))).toEqual([seven, ...twelve]);
  expect(window.complaints).toEqual([]);
});

test.concurrent("a bar wider than the window scrolls inside of the score, and the other bars stay in it", async ({
  expect,
}) => {
  const { window } = await openAlternating("12", 641);
  const last = "Bar 1, beat 4 3/4, string 1: E6, sounds E5, string 1 fret 12, thirty-second";
  expect(await window.text()).toBe(last);
  expect(await window.caretInSight()).toBe(true);
  expect(await scrolled(window)).toBeGreaterThan(300);
  expect(await window.drawingWidth()).toBeGreaterThan(641);

  // The first beat comes back with the clef before it.
  expect(await clefInSight(window)).toBe(false);
  await window.press("Home");
  expect(await window.text()).toMatch(/^Bar 1, beat 1, string 1: E6/);
  expect(await window.caretInSight()).toBe(true);
  expect(await clefInSight(window)).toBe(true);
  await window.press("End");
  expect(await window.text()).toBe("Bar 1, beat 4 7/8, string 1: empty");
  expect(await window.caretInSight()).toBe(true);

  // A step to a place that is in sight already moves nothing.
  const end = await scrolled(window);
  await window.press("ArrowLeft");
  expect(await window.text()).toBe(last);
  expect(await scrolled(window)).toBe(end);

  // Without the keyboard: the wheel leads to the end of the bar as well, and a click finds its last note.
  await window.press("Home");
  await wheelOnSheet(window);
  await expect
    .poll(async () => {
      await window.page.mouse.wheel(400, 0);
      const last = (await window.frets()).at(-1);
      if (!last) throw new Error("the last fret is missing");
      const sheet = await window.sheetClient();
      return last.x + last.width / 2 - (sheet.x + sheet.width);
    })
    .toBeLessThan(0);
  await window.click((await window.frets()).at(-1));
  expect(await window.text()).toBe(last);

  // A message stands beside the note it speaks of, and both are in sight.
  await window.press("2", "3");
  expect(await window.message()).toBe(NO_FRET_23);
  expect(await window.caretInSight()).toBe(true);
  expect(await messageInSight(window)).toBe(true);
  await window.press("Escape");

  // The next bar fits, so the whole of it returns.
  await window.press(window.shortcuts.nextBar);
  expect(await window.text()).toBe("Bar 2, beat 1, string 1: empty");
  expect(await clefInSight(window)).toBe(true);
  expect(window.complaints).toEqual([]);
});

test.concurrent("a wheel that goes past the clef does not leave the page", async () => {
  const window = await desk.open();
  await window.press("7");
  const note = await window.text();
  expect(note).toContain("Bar 1, beat 1, string 1: B5,");
  await window.click(await window.headOf("7"));
  expect(await window.text()).toContain("Bar 1, beat 1, at B5:");
  const [fret] = await window.frets();
  if (!fret) throw new Error("the TAB note is missing");
  expect(fret.text).toBe("7");
  await window.page.mouse.move(fret.x, fret.y);
  // Chrome takes this for the gesture that goes back in its history, and goes there with the next click.
  await window.page.mouse.wheel(-450, 0);
  await window.page.waitForTimeout(500);
  await window.click((await window.frets())[0]);
  await window.page.waitForTimeout(500);
  expect(window.page.url()).toContain("localhost");
  expect(await window.text()).toBe(note);
  expect(await window.hasFocus()).toBe(true);
  await window.press(window.shortcuts.firstBar);
  expect(await window.text()).toBe(note);
  expect(window.complaints).toEqual([]);
});

test.concurrent("the credit of alphaTab stays in sight above a bar that is wider than the window", async () => {
  // Only a score of more than ten bars has the credit.
  const window = await openNarrow(641, "longGuitar");
  const { firstBar, nextBar } = window.shortcuts;
  await window.press(firstBar);
  const usual = await window.credit();
  expect(await window.drawingWidth()).toBeLessThanOrEqual(641);
  // Four 32nds with gaps between them take the place of the rest on beat 4.
  await window.press(nextBar, "ArrowLeft");
  expect(await window.text()).toBe("Bar 1, beat 4, string 1: quarter rest");
  await window.press("Delete", ...Array(4).fill(["1", "2", "ArrowRight", "ArrowRight"]).flat(), firstBar);
  expect(await window.drawingWidth()).toBeGreaterThan(641);

  const sheet = window.page.locator(".sheet");
  await sheet.evaluate((sheet) => sheet.scrollTo(0, 0));
  const credit = await window.credit();
  if (!usual || !credit) throw new Error("the credit is missing");
  expect(credit.width).toBeGreaterThan(100);
  expect(credit.x).toBeCloseTo(usual.x, 0);
  const client = await window.sheetClient();
  expect(credit.x).toBeGreaterThanOrEqual(client.x);
  expect(credit.x + credit.width).toBeLessThan(client.x + client.width);
  expect(credit.y).toBeGreaterThanOrEqual(client.y);
  expect(credit.y + credit.height).toBeLessThan(client.y + client.height);
  expect(window.complaints).toEqual([]);
});

test.concurrent.each([
  { before: "an ordinary", open: async () => ({ window: await openNarrow(641), filled: null }) },
  { before: "a dense", open: () => openAlternating("12", 641) },
])("a message in a bar that fits moves nothing sideways after $before bar", async ({ open }) => {
  const { window, filled } = await open();
  // Only a dense bar reaches over the edge.
  expect((await window.drawingWidth()) > 641).toBe(filled !== null);
  await window.press(window.shortcuts.nextBar, "End");
  expect(await window.drawingRoom()).toBe(641);
  const start = await scrolled(window);
  const expectInSight = async (step: string) => {
    expect(await window.text(), step).toBe("Bar 2, beat 4 7/8, string 1: empty");
    expect(Math.abs((await scrolled(window)) - start), step).toBeLessThanOrEqual(1);
    expect(await clefInSight(window), step).toBe(true);
    expect(await window.caretInSight(), step).toBe(true);
  };
  await expectInSight("before the message");

  const refused = await window.change("2", "3");
  expect(refused.reply).toMatchObject({ result: "refused", refusal: { message: NO_FRET_23 } });
  expect(refused.page.score.revision).toBe(filled?.page.score.revision ?? "0");
  expect(await window.message()).toBe(NO_FRET_23);
  await expectInSight("beside the message");
  expect(await messageInSight(window)).toBe(true);

  await window.press("Escape");
  expect(await window.boxes("message")).toEqual([]);
  await expectInSight("after the message");

  // The refusal is no step of the history: Undo takes back the last note of the dense bar.
  if (filled) {
    const undone = await window.change(window.shortcuts.undo);
    expect(undone.reply).toMatchObject({ result: "done", revision: "17", change: { kind: "undone" } });
    expect(notesOf(undone)).toEqual(notesOf(filled).slice(0, -1));
    const redone = await window.change(window.shortcuts.redo);
    expect(redone.reply).toMatchObject({ result: "done", revision: "18", change: { kind: "redone" } });
    expect(notesOf(redone)).toEqual(notesOf(filled));
  }
  expect(window.complaints).toEqual([]);
});

test.concurrent("the finding of every conflict is in sight in a bar that is wider than the window", async () => {
  const window = await openNarrow(641);
  // Eight 32nds, each with two notes on string 2.
  const conflict = ["1", "2", "ArrowDown", "1", "2", "ArrowUp", "Alt+ArrowDown", "ArrowRight", "ArrowUp"];
  await window.press(...Array(8).fill(conflict).flat(), "Home", "ArrowDown");
  // The walk ends one conflict early. This Chrome hides its scroll bars and cannot scroll to the very end.
  for (const key of ["ArrowRight", "ArrowLeft"]) {
    for (let index = 0; index < 7; index += 1) {
      if (index > 0) await window.press(key);
      const place = `${key} to ${await window.text()}`;
      expect(place).toMatch(/ to Bar 1, beat \d.*, string 2: E6/);
      expect(await window.message(), place).toBe("One string cannot sound two notes at once.");
      expect(await window.isInSight("message"), place).toBe(true);
      expect(await window.caretInSight(), place).toBe(true);
    }
  }
  expect(window.complaints).toEqual([]);
});

test.concurrent.each([
  { setup: "on a full-width sheet", width: 1360, room: 1281 },
  { setup: "with both side panes open", width: 1740, room: null },
])("a line that fits comes back as a whole after the far end of a dense bar $setup", async ({ width, room }) => {
  const window = await desk.open({ width });
  if (room === null) {
    expect(await window.page.locator(panes["Editing palette"]).isVisible()).toBe(true);
    expect(await window.page.locator(panes.Inspector).isVisible()).toBe(true);
  } else {
    await giveRoom(window, room);
  }
  const { zoomIn, firstBar } = window.shortcuts;
  await window.press("-", "-", "-", zoomIn, zoomIn, zoomIn);
  const paper = await window.drawingRoom();
  expect(await window.drawingWidth()).toBeLessThanOrEqual(paper);
  await window.press(...Array(16).fill(["1", "2", "ArrowRight", "ArrowRight"]).flat());
  // The dense bar has a line of its own. Two bars share each of the next lines.
  expect(await window.drawingRoom()).toBe(paper);
  expect(await window.drawingWidth()).toBeGreaterThan(paper + 100);
  const positions: Point[] = [];
  for (const bar of [2, 3, 4, 5]) {
    await window.press(firstBar, "End");
    expect(await scrolled(window)).toBeGreaterThan(100);
    await window.goTo(bar);
    expect(await window.text()).toBe(`Bar ${bar}, beat 1, string 1: empty`);
    expect([bar, await clefInSight(window), await scrolled(window)]).toEqual([bar, true, 0]);
    // The line also has room for some ledger lines.
    const [sheet, [guide], [drawing]] = [
      await window.sheetClient(),
      await window.boxes("guide"),
      await window.boxes("drawing"),
    ];
    if (!guide || !drawing) throw new Error("the guide or drawing is missing");
    positions.push({ x: guide.x - drawing.x, y: guide.y - drawing.y });
    const room = [guide.y - sheet.y, sheet.y + sheet.height - guide.y - guide.height];
    expect(Math.min(...room), `bar ${bar}`).toBeGreaterThan(40);
  }
  const [two, three, four, five] = positions;
  if (!two || !three || !four || !five) throw new Error("an adjacent bar is missing");
  expect(two.y).toBeCloseTo(three.y, 0);
  expect(two.x).toBeLessThan(three.x);
  expect(four.y).toBeCloseTo(five.y, 0);
  expect(four.x).toBeLessThan(five.x);
  expect(four.y).toBeGreaterThan(two.y);
  // So it does at any beat, when somebody has scrolled away and goes on with the keyboard.
  await window.page.locator(".sheet").evaluate((sheet) => sheet.scrollBy(200, 0));
  await window.press("ArrowRight");
  expect(await window.text()).toBe("Bar 5, beat 1 1/8, string 1: empty");
  expect([await clefInSight(window), await scrolled(window)]).toEqual([true, 0]);
  expect(window.complaints).toEqual([]);
});
