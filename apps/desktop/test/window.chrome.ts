import { afterAll, beforeAll, describe, expect, test } from "vitest";
import type { Intent, Page, PageRequest, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window as EditorWindow, type Point } from "./chrome.ts";
import { moveMeters } from "./probe.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const near = (a: Point | undefined, b: Point | undefined, distance = 4) =>
  a !== undefined && b !== undefined && Math.hypot(a.x - b.x, a.y - b.y) <= distance;

test.concurrent("the first walkthrough needs no click, and both views mark the same note", async () => {
  const window = await desk.open();
  expect(await window.hasFocus()).toBe(true);
  expect(await window.text()).toBe("Bar 1, beat 1, string 1: empty");

  const walk: [string[], string][] = [
    [["0"], "Bar 1, beat 1, string 1: E5, sounds E4, string 1 fret 0, quarter"],
    [["2", "Enter"], "Bar 1, beat 1, string 1: F♯5, sounds F♯4, string 1 fret 2, quarter"],
    [["Alt+ArrowDown"], "Bar 1, beat 1, string 2: F♯5, sounds F♯4, string 2 fret 7, quarter"],
    [[window.shortcuts.undo], "Bar 1, beat 1, string 1: F♯5, sounds F♯4, string 1 fret 2, quarter"],
    [[window.shortcuts.redo], "Bar 1, beat 1, string 2: F♯5, sounds F♯4, string 2 fret 7, quarter"],
  ];
  for (const [keys, text] of walk) {
    await window.press(...keys);
    expect(await window.text()).toBe(text);
    expect(await window.hasFocus()).toBe(true);
    const [heads, frets, marks] = [await window.heads(), await window.frets(), await window.marks("selection")];
    expect([heads.length, frets.length, marks.length]).toEqual([1, 1, 2]);
    expect(marks.some((mark) => near(mark, heads[0]))).toBe(true);
    expect(marks.some((mark) => near(mark, frets[0]))).toBe(true);
  }

  await window.press("2", "3");
  expect(await window.message()).toBe("There is no fret 23. The highest fret is 22.");
  // It begins beside the note, although the bar is too short for it.
  const [[message], [guide]] = [await window.boxes("message"), await window.boxes("guide")];
  expect(message?.x).toBeCloseTo((guide?.x ?? Number.NaN) - 20, 0);
  expect(await window.text()).toBe(walk[4]?.[1]);
  expect(await window.hasFocus()).toBe(true);
  expect(window.complaints).toEqual([]);
});

describe.each([1, 1.5, 2])("on a display with %s pixels for each point", (scale) => {
  test.concurrent("a click finds the same note in both views, whatever moved the music", async () => {
    const window = await desk.open({ scale, width: 1740 });
    // A chord, a rest, an empty beat, and one more note.
    await window.press("0", "ArrowDown", "0", "ArrowRight", "r", "ArrowRight", "ArrowRight", "5");
    const notes = [
      { beat: "beat 1", string: "string 1", pitch: "E5", note: "E5, sounds E4, string 1 fret 0, quarter" },
      { beat: "beat 1", string: "string 2", pitch: "B4", note: "B4, sounds B3, string 2 fret 0, quarter" },
      { beat: "beat 4", string: "string 2", pitch: "E5", note: "E5, sounds E4, string 2 fret 5, quarter" },
    ];
    const check = async (moved: string) => {
      for (const [index, { beat, string, note, pitch }] of notes.entries()) {
        // A click may scroll the bar into sight, so every place is read anew.
        const fret = async () => (await window.frets())[index];
        const head = async () => (await window.heads())[index];
        await window.click(await fret());
        expect(await window.text(), moved).toBe(`Bar 1, ${beat}, ${string}: ${note}`);
        expect(near((await window.marks("caret"))[0], await fret()), moved).toBe(true);
        await window.click(await head());
        expect(await window.text(), moved).toBe(`Bar 1, ${beat}, at ${pitch}: ${note}`);
        expect(near((await window.marks("caret"))[0], await head()), moved).toBe(true);
      }
      expect([(await window.frets()).length, (await window.heads()).length], moved).toEqual([3, 3]);
    };
    await check("after the entry");
    expect(await window.drawingRoom()).toBeGreaterThan(1200);
    expect(await window.drawingWidth()).toBeGreaterThan(1200);
    await window.page.setViewportSize({ width: 820, height: 600 });
    await window.settle();
    expect(await window.drawingWidth()).toBeLessThanOrEqual(await window.drawingRoom());
    await check("after a resize");
    await window.press(window.shortcuts.zoomIn, window.shortcuts.zoomIn);
    await check("after a larger size");
    await window.page.locator(".sheet").evaluate((sheet) => sheet.scrollBy(0, 40));
    await check("after scrolling");
    await window.press(window.shortcuts.resetZoom, window.shortcuts.undo);
    expect((await window.heads()).length).toBe(2);
    await window.press(window.shortcuts.redo);
    await check("after undo and redo");
    expect(window.complaints).toEqual([]);
  });

  test.concurrent("an empty place under the pointer is the place that the keys reach", async () => {
    const window = await desk.open({ scale });
    await window.press(window.shortcuts.nextBar, "ArrowRight", "ArrowRight", "ArrowDown", "ArrowDown", "ArrowDown");
    const text = "Bar 2, beat 3, string 4: empty";
    expect(await window.text()).toBe(text);
    const [target] = await window.marks("caret");
    if (!target) throw new Error("there is no caret");
    await window.press(window.shortcuts.firstBar);
    expect(await window.text()).not.toBe(text);
    await window.click(target);
    expect(await window.text()).toBe(text);
    // No click so far has changed the music.
    expect(await window.page.getByRole("button", { name: "Undo" }).isDisabled()).toBe(true);
    await window.press("9");
    expect(await window.text()).toBe("Bar 2, beat 3, string 4: B4, sounds B3, string 4 fret 9, quarter");
  });
});

test.concurrent("a note far from its staff is found where it is drawn, at every size", async () => {
  const window = await desk.open();
  const { firstBar, nextBar, resetZoom, zoomIn } = window.shortcuts;
  // The lowest note of the guitar hangs close to the TAB, the highest one close to the bars above.
  await window.press("ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown", "0");
  const toBar5 = [nextBar, nextBar, nextBar, nextBar];
  await window.press(...toBar5, "ArrowUp", "ArrowUp", "ArrowUp", "ArrowUp", "ArrowUp", "2", "2");
  for (const larger of [[], [zoomIn], [zoomIn, zoomIn, zoomIn]]) {
    await window.press(resetZoom, ...larger, firstBar, "ArrowRight", "ArrowRight");
    await window.click(await window.headOf("0"));
    expect(await window.text(), larger.join()).toBe("Bar 1, beat 1, at E3: E3, sounds E2, string 6 fret 0, quarter");
    await window.press(...toBar5, "ArrowRight", "ArrowRight");
    expect(await window.text(), larger.join()).toMatch(/^Bar 5, beat 3, .*: empty$/);
    await window.click(await window.headOf("22"));
    expect(await window.text(), larger.join()).toBe("Bar 5, beat 1, at D7: D7, sounds D6, string 1 fret 22, quarter");
  }
});

test.concurrent("clicks beside the music change nothing", async () => {
  const window = await desk.open();
  const before = await window.text();
  const points = await window.blankPoints(".sheet");
  // Sample the blank paper around the actual drawing, including both sides and different rows.
  expect(new Set(points.map(({ x }) => x)).size).toBeGreaterThan(2);
  expect(new Set(points.map(({ y }) => y)).size).toBeGreaterThan(5);
  expect(points.length).toBeGreaterThanOrEqual(104);
  for (let click = 0; click < 104; click += 1) {
    await window.click(points[Math.floor((click * points.length) / 104)]);
  }
  expect(await window.text()).toBe(before);
  expect(await window.heads()).toEqual([]);
  expect(await window.page.getByRole("button", { name: "Undo" }).isDisabled()).toBe(true);
  expect(await window.hasFocus()).toBe(true);
});

test.concurrent("the mouse never takes the keyboard away from the score", async () => {
  const window = await desk.open();
  await window.press("7");
  await window.page.getByRole("button", { name: "Undo" }).click();
  await window.press("0");
  expect(await window.text()).toBe("Bar 1, beat 1, string 1: E5, sounds E4, string 1 fret 0, quarter");
  await window.page.getByRole("button", { name: "Half" }).click();
  await window.press("ArrowRight");
  expect(await window.text()).toBe("Bar 1, beat 3, string 1: empty");

  // D5 needs another string, and a click may pick it.
  await window.press("ArrowLeft", window.shortcuts.staff, "d");
  await window.page.getByRole("option", { name: "String 3, fret 7" }).click();
  await window.settle();
  expect(await window.text()).toBe("Bar 1, beat 1, at D5: D5, sounds D4, string 3 fret 7, half");
  expect(await window.hasFocus()).toBe(true);
});

test.concurrent("the buttons at the ends of a window lead on and keep the keyboard with the score", async () => {
  const window = await desk.open();
  await window.choose("longGuitar");
  await window.press(window.shortcuts.firstBar);
  // Bar 25 stands in its window where bar 17 stands in the one before, so only the drawing is new.
  for (const bar of [17, 25]) {
    await window.page.getByRole("button", { name: "Later bars" }).click();
    await window.settle();
    expect(await window.text()).toMatch(new RegExp(`^Bar ${bar}, beat 1,`));
    expect(await window.caretInSight(), `bar ${bar}`).toBe(true);
  }
  await window.press("5");
  expect(await window.text()).toContain("string 1 fret 5");
  await window.press(window.shortcuts.lastBar, window.shortcuts.firstBar, window.shortcuts.lastBar);
  await window.page.getByRole("button", { name: "Earlier bars" }).click();
  await window.settle();
  expect(await window.text()).toMatch(/^Bar 240, beat 1,/);
  expect(await window.hasFocus()).toBe(true);
  // By keyboard as well. A window begins half its length before its bar, and in the first one the button itself goes away.
  await window.press(window.shortcuts.firstBar);
  for (const [name, bar] of [
    ["Later bars", 17],
    ["Earlier bars", 8],
  ] as const) {
    await window.page.getByRole("button", { name }).focus();
    await window.press("Enter");
    expect(await window.text()).toMatch(new RegExp(`^Bar ${bar},`));
    expect(await window.hasFocus()).toBe(true);
  }
  expect(await window.page.getByRole("button", { name: "Earlier bars" }).count()).toBe(0);
});

test.concurrent.each([
  { length: "Eighth", steps: 1, place: "1 1/2" },
  { length: "Thirty-second", steps: 7, place: "1 7/8" },
])("a click on the other staff of a piano lands on beat $place under the pointer", async ({ length, steps, place }) => {
  const window = await desk.open();
  await window.choose("piano");
  // Bar 3 is empty in both hands.
  await window.page.getByRole("button", { name: length, exact: true }).click();
  const { firstBar, nextBar } = window.shortcuts;
  await window.press(firstBar, nextBar, nextBar, ...Array(steps).fill("ArrowRight"));
  expect(await window.text()).toContain(`Bar 3, beat ${place},`);
  const [guide] = await window.marks("guide");
  const clefs = await window.bassClefs();
  await window.click(guide && { x: guide.x, y: clefs.find(({ y }) => y > guide.y)?.y ?? 0 });
  expect(await window.text()).toContain(`Bar 3, beat ${place},`);
  await window.press("c");
  expect(await window.text()).toContain(`Bar 3, beat ${place}, at C♯3: C♯3,`);
});

test.concurrent.each([
  { suffix: "", songOpen: false },
  { suffix: " with Song open", songOpen: true },
])("a click on the other hand of a piano ends a refusal without moving the sheet$suffix", async ({ songOpen }) => {
  const window = await desk.open({ width: 1000, height: 600 });
  const { zoomIn, firstBar } = window.shortcuts;
  await window.choose("piano");
  if (songOpen) {
    await window.togglePane("Inspector");
    await window.page.getByRole("tab", { name: "Song", exact: true }).click();
    expect(await window.page.getByRole("button", { name: "Edit song information" }).isEnabled()).toBe(true);
    await window.page.locator(".sheet").focus();
    await window.settle();
  }
  await window.press(zoomIn, zoomIn, zoomIn, firstBar, "+");
  expect((await window.boxes("message")).length).toBe(1);
  const sheet = window.page.locator(".sheet");
  await sheet.evaluate((sheet) => sheet.scrollTo(0, sheet.scrollHeight));
  await window.settle();
  expect(await window.caretInSight()).toBe(false);
  const originalCaret = await window.text();
  const originalMessage = await window.message();
  const originalScroll = await sheet.evaluate(({ scrollTop }) => scrollTop);
  const moves = await sheet.evaluateHandle((sheet) => {
    const moves: number[] = [];
    sheet.addEventListener("scroll", () => moves.push(sheet.scrollTop));
    return moves;
  });
  // Rust lists the places of the other hand first. Until then the caret is where it was.
  const clef = (await window.bassClefs()).at(-1);
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  type Target = { requested: string; returned: string; bar: number | undefined };
  let arrived: (target: Target | null) => void = () => {};
  const ready = new Promise<Target | null>((resolve) => {
    arrived = resolve;
  });
  await window.page.route("**/session", async (route) => {
    const request = route.request().postDataJSON();
    if (request?.call !== "read") return route.continue();
    const response = await route.fetch();
    const { ok: page } = (await response.json()) as { ok?: Page };
    arrived(page ? { requested: request.page.staff, returned: page.staff, bar: page.stops[page.caret]?.number } : null);
    await held;
    await route.fulfill({ response });
  });
  const click = window.click(clef && { x: clef.x + 260, y: clef.y });
  const deadline = setTimeout(() => arrived(null), 5000);
  try {
    const target = await ready;
    if (!target) throw new Error("Missing the other staff's score page.");
    expect(target).toMatchObject({ returned: target.requested, bar: 4 });
    await window.page.evaluate(
      () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
    );
    expect(await window.text()).toBe(originalCaret);
    expect(await window.boxes("message")).toHaveLength(1);
    expect(await window.message()).toBe(originalMessage);
    expect(await sheet.evaluate(({ scrollTop }) => scrollTop)).toBe(originalScroll);
    expect(await moves.jsonValue()).toEqual([]);
  } finally {
    clearTimeout(deadline);
    release();
    await click;
    await window.page.unrouteAll({ behavior: "wait" });
  }
  expect(await window.boxes("message")).toEqual([]);
  expect(await window.caretInSight()).toBe(true);
  expect(await window.text()).toMatch(/^Bar 4,/u);
  expect(await moves.jsonValue()).toEqual([]);
});

test.concurrent("the window shows waiting digits, findings, warnings and the string that a choice would take", async () => {
  const window = await desk.open();
  await window.press("2");
  expect(await window.page.locator(".caret").innerText()).toBe("2");
  await window.press("Escape", "0", window.shortcuts.staff, "d");
  // The third string is two lines of 13 points and 1.25 scale below the first.
  const top = (await window.frets())[0];
  const offer = async () => (await window.marks("offer"))[0];
  expect(await window.page.locator(".offer").innerText()).toBe("3");
  expect(near(await offer(), top && { x: top.x, y: top.y + 13 * 1.25 })).toBe(true);
  await window.press("ArrowDown");
  expect(await window.page.locator(".offer").innerText()).toBe("7");
  expect(near(await offer(), top && { x: top.x, y: top.y + 26 * 1.25 })).toBe(true);
  // Any other key waits, and the window says so.
  await window.press("r");
  expect(await window.page.locator(".message").innerText()).toContain("1 more key waits for your decision.");
  // Undo takes back the pitch in question, not one that is chosen later.
  await window.press(window.shortcuts.undo);
  expect(await window.page.locator(".offer").count()).toBe(0);
  // The rest that waited is written now. The note comes back.
  expect(await window.text()).toContain("rest");
  await window.press(window.shortcuts.undo);
  expect(await window.text()).toContain("string 1 fret 0");
  // Two notes on string 2: both are marked, and the reason is in words.
  await window.press(window.shortcuts.tab, "ArrowDown", "0", "ArrowUp", "Alt+ArrowDown");
  expect(await window.page.locator(".finding").innerText()).toBe("One string cannot sound two notes at once.");
  expect((await window.marks("warning")).length).toBeGreaterThanOrEqual(2);
});

test.concurrent("a screen reader hears a refusal again that says the same, but no question twice", async () => {
  const window = await desk.open();
  // A live region speaks when something in it is new, so the test marks what has been said.
  const text = window.page.locator(".message > p").first();
  const say = () => text.evaluate((text) => text.setAttribute("data-said", ""));
  const isNew = () => text.evaluate((text) => !text.hasAttribute("data-said"));
  await window.press("0", "ArrowRight", "0", "ArrowLeft", "+");
  const overlap = await window.message();
  expect(overlap).toMatch(/^This would overlap/);
  await say();
  await window.press("+");
  expect(await window.message()).toBe(overlap);
  expect(await isNew()).toBe(true);
  // The arrow keys move the choice, and the list tells that itself.
  await window.press("Escape", window.shortcuts.staff, "d");
  expect(await window.message()).toContain("This pitch needs another string.");
  await say();
  await window.press("ArrowDown");
  expect(await isNew()).toBe(false);
});

test.concurrent("retrying a lost Open receipt preserves the old score and moves focus from its sheet", async () => {
  const window = await desk.open();
  const { page } = window;
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  try {
    const { page: guitar } = await window.change("3");
    const list = page.getByRole("tablist", { name: "Open scores", exact: true });
    const picker = page.getByRole("combobox", { name: "Open a score", exact: true });
    const active = list.getByRole("tab", { selected: true });
    const original = list.locator(`[data-document="${guitar.score.session}"]`);
    const openings: unknown[] = [];
    let committed: Page | undefined;
    let replayed: Page | undefined;
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request?.call !== "open" || request.score !== "piano") return route.continue();
      openings.push(request);
      const response = await route.fetch();
      const opened = ((await response.json()) as { ok?: Page }).ok;
      if (!opened) throw new Error("The Open did not reach Rust");
      if (committed) {
        replayed = opened;
        await held;
        await route.fulfill({ response });
        return;
      }
      committed = opened;
      // The first real session exists, but its response never reaches the editor.
      await route.fulfill({ json: {} });
    });
    await picker.focus();
    await picker.selectOption("piano");
    await window.settle();
    const retry = page.getByRole("button", { name: "Check Open result", exact: true });
    await retry.waitFor();
    expect(await page.getByText(/Open result is unknown/iu).count()).toBe(1);
    expect(await list.getByRole("tab").count()).toBe(1);
    expect(await original.getAttribute("aria-selected")).toBe("true");
    expect(await window.text()).toContain("string 1 fret 3");
    expect(openings).toEqual([
      expect.objectContaining({ documentOperation: expect.stringMatching(/^[0-9a-f]{32}$/u) }),
    ]);

    if (!committed) throw new Error("Missing the committed Piano session");
    const piano = committed.score.session;
    const [replay] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "open",
      ),
      (async () => {
        await retry.click();
        await expect.poll(() => replayed?.score.session).toBe(piano);
        expect(await original.getAttribute("aria-selected")).toBe("true");
        // Move back to the old sheet while the new score's reply is held.
        await page.getByRole("application", { name: "Score", exact: true }).focus();
        expect(await window.hasFocus()).toBe(true);
        expect(await window.text()).toContain("string 1 fret 3");
        release();
      })(),
    ]);
    await window.settle();
    expect(openings).toEqual([openings[0], openings[0]]);
    expect(await replay.json()).toMatchObject({ ok: { score: { session: piano } } });
    expect(await list.getByRole("tab").count()).toBe(2);
    expect(await active.getAttribute("title")).toBe("Piano");
    expect(await active.getAttribute("data-document")).toBe(piano);
    expect(await retry.count()).toBe(0);
    expect(await window.hasFocus()).toBe(true);
    await original.click();
    await window.settle();
    expect(await window.text()).toContain("string 1 fret 3");
    expect(await page.getByRole("button", { name: "Undo", exact: true }).isEnabled()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await page.close();
  }
});

test.concurrent("startup shows an unknown Open result and retries its original request", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const requests: unknown[] = [];
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request?.call === "open") {
        requests.push(request);
        if (requests.length === 1) return window.abortExpectedRequest(route);
      }
      await route.continue();
    });
    await page.reload();
    const alert = page.getByRole("alert").filter({ hasText: /Open result is unknown/iu });
    const retry = alert.getByRole("button", { name: "Check Open result", exact: true });
    await retry.waitFor();
    expect(await page.locator(".caret").count()).toBe(0);
    expect(requests).toEqual([
      expect.objectContaining({ score: "guitar", documentOperation: expect.stringMatching(/^[0-9a-f]{32}$/u) }),
    ]);
    await retry.click();
    await page.waitForSelector(".caret");
    await window.settle();
    expect(requests).toEqual([requests[0], requests[0]]);
    expect(await alert.count()).toBe(0);
    const list = page.getByRole("tablist", { name: "Open scores", exact: true });
    expect(await list.getByRole("tab").count()).toBe(1);
    expect(await list.getByRole("tab", { name: "Guitar", selected: true, exact: true }).count()).toBe(1);
    expect(await window.hasFocus()).toBe(true);
  } finally {
    await page.close();
  }
});

test.concurrent("the whole list of ways to play a pitch comes in sight", async () => {
  const window = await desk.open();
  const { zoomIn, staff, nextBar } = window.shortcuts;
  await window.press(zoomIn, zoomIn, zoomIn, staff);
  for (const bar of [2, 3, 4]) {
    await window.press(nextBar, "d");
    expect(await window.text()).toMatch(`Bar ${bar}, beat 1, at D5: empty`);
    // Frets 3, 7, 12, 17 and 22 of the strings 2 to 6.
    expect(await window.page.locator(".choices > div").count()).toBe(5);
    expect(await window.isInSight("message"), `bar ${bar}`).toBe(true);
    expect(await window.caretInSight(), `bar ${bar}`).toBe(true);
    // The line about a key that waits makes the message longer.
    await window.press("ArrowRight");
    expect(await window.message()).toContain("1 more key waits for your decision.");
    expect(await window.isInSight("message"), `bar ${bar}, longer`).toBe(true);
    await window.press("Escape");
  }
  // A low window has no room for both. The question goes first, and the caret comes back after it.
  await window.page.setViewportSize({ width: 1360, height: 480 });
  for (const answer of ["Escape", "Enter"]) {
    await window.press(nextBar, "d");
    expect(await window.isInSight("message"), answer).toBe(true);
    expect(await window.caretInSight(), answer).toBe(false);
    await window.press("ArrowDown");
    expect(await window.isInSight("message"), answer).toBe(true);
    await window.press(answer);
    expect(await window.boxes("message"), answer).toEqual([]);
    expect(await window.caretInSight(), answer).toBe(true);
  }
  expect(window.complaints).toEqual([]);
});

test.concurrent("a finding comes in sight as a whole, also after one with the same words", async () => {
  const window = await desk.open();
  const { zoomIn } = window.shortcuts;
  await window.press(zoomIn, zoomIn, zoomIn);
  // Bars 3 and 7 begin a line each, and no window of this height shows both. On their first beats two notes share
  // string 2, one place below the other.
  for (const bar of [3, 7]) {
    await window.goTo(bar);
    await window.press("0", "ArrowDown", "0", "ArrowUp", "Alt+ArrowDown", "ArrowUp");
  }
  await window.press("ArrowDown");
  const [first] = await window.marks("caret");
  for (const bar of [3, 7, 3]) {
    await window.goTo(bar);
    expect(await window.text()).toContain(`Bar ${bar}, beat 1, string 2: E5,`);
    expect((await window.marks("caret"))[0]?.x).toBe(first?.x);
    expect(await window.message()).toBe("One string cannot sound two notes at once.");
    expect(await window.isInSight("message"), `bar ${bar}`).toBe(true);
    expect(await window.caretInSight(), `bar ${bar}`).toBe(true);
  }
  // A low window shows the caret in the TAB with the finding, but not the whole bar.
  await window.page.setViewportSize({ width: 1360, height: 480 });
  await window.settle();
  expect(await window.isInSight("message")).toBe(true);
  expect(await window.caretInSight()).toBe(true);
  // It has no room for the finding and the staff. A finding asks nothing, so the caret goes first.
  await window.press(window.shortcuts.staff);
  expect(await window.text()).toContain("Bar 3, beat 1, at E5: E5,");
  expect(await window.isInSight("message")).toBe(false);
  expect(await window.caretInSight()).toBe(true);
  // A refusal has to be read, so it goes before the caret until the next key. A dotted whole note does not fit.
  await window.press("+", "+", ".");
  expect(await window.page.locator(".message").getAttribute("role")).toBe("alert");
  expect(await window.isInSight("message")).toBe(true);
  expect(await window.caretInSight()).toBe(false);
  await window.press("Escape");
  expect(await window.caretInSight()).toBe(true);
  expect(window.complaints).toEqual([]);
});

test.each(["keyboard", "Previous bar", "Next bar", "Bar field", "track map"] as const)(
  "settles score tools after %s without scrolling",
  async (route) => {
    const window = await desk.open({ width: 1440, height: 900 });
    const { page, shortcuts } = window;
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    try {
      for (const bar of [1, 2]) {
        await window.goTo(bar);
        await window.change("7");
        await window.press("ArrowRight");
        await window.change("5");
        await window.press("Home");
      }
      const target = route === "Next bar" ? 2 : 1;
      if (target === 2) await window.goTo(1);
      const scrolls = await sheet.evaluateHandle((element) => {
        const events: number[] = [];
        element.addEventListener("scroll", () => events.push(element.scrollTop));
        return events;
      });
      if (route === "keyboard") await window.press(shortcuts.nextBar.replace("Right", "Left"));
      else if (route === "Bar field") await window.goTo(1);
      else await button(route === "track map" ? "Go to bar 1" : route).click();
      await window.settle();
      expect(await window.text()).toMatch(new RegExp(`^Bar ${target}, beat 1, string 1: .*fret 7`, "u"));
      await button("Edit").click();
      const cut = page.getByRole("menuitem", { name: "Cut", exact: true });
      const copy = page.getByRole("menuitem", { name: "Copy", exact: true });
      expect.soft(await cut.getAttribute("aria-disabled")).toBeNull();
      expect.soft(await copy.getAttribute("aria-disabled")).toBeNull();
      await window.press("Escape");
      for (const name of [
        "Bend",
        "Shift slide",
        "Ghost note",
        "Natural harmonic",
        "Artificial harmonic",
        "Tremolo picking, sixteenths",
      ]) {
        expect.soft(await button(name).isEnabled(), name).toBe(true);
      }
      expect(await scrolls.jsonValue()).toEqual([]);
      await scrolls.dispose();
    } finally {
      await page.close();
    }
  },
);

test("settles score tools after a checked track change", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const track = (number: number) =>
      page.locator(".overview-map").getByRole("button", {
        name: `Select track ${number}`,
        exact: true,
      });
    const checked = async (number: number) => {
      const response = page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "read",
      );
      await track(number).click();
      const { ok: projection } = (await (await response).json()) as { ok?: Page };
      if (!projection) throw new Error("Missing checked track projection.");
      expect(projection.staff).toBe(projection.score.parts[number - 1]?.staves[0]?.staff);
      await window.settle();
    };
    await checked(2);
    await window.change("7");
    await checked(1);
    await checked(2);
    expect(await window.text()).toMatch(/fret 7/u);
    expect(await page.getByRole("button", { name: "Natural harmonic", exact: true }).isEnabled()).toBe(true);
    expect(await page.getByRole("button", { name: "Ghost note", exact: true }).isEnabled()).toBe(true);
  } finally {
    await page.close();
  }
});

test("the Edit menu can paste the copied beat after a Bar jump to an empty destination", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  const edit = page.getByRole("button", { name: "Edit", exact: true });
  const entry = (name: string) => page.getByRole("menuitem", { name, exact: true });
  const submits: string[] = [];
  try {
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const body = request.postDataJSON();
      if (body?.call === "submit") submits.push(body.intent.action.passage?.command ?? body.intent.action.do);
    });
    await window.change("3");
    await window.goTo(3);
    await edit.click();
    expect(await entry("Paste").getAttribute("aria-disabled")).toBe("true");
    await window.press("Escape");
    await window.goTo(1);
    await edit.click();
    await entry("Copy").click();
    await window.settle();
    await window.goTo(3);
    expect(await window.text()).toBe("Bar 3, beat 1, string 1: empty");
    expect(await page.getByRole("button", { name: "Bend", exact: true }).isDisabled()).toBe(true);
    await edit.click();
    expect(await entry("Paste").getAttribute("aria-disabled")).toBeNull();
    await entry("Paste").click();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 3, beat 1, string 1: .*fret 3/u);
    expect(submits).toEqual(["edit", "copy", "paste"]);
  } finally {
    await page.close();
  }
});

async function expectNavigationTools(window: EditorWindow, enabled: boolean) {
  const { page } = window;
  for (const name of ["Bend", "Ghost note"]) {
    expect(await page.getByRole("button", { name, exact: true }).isEnabled(), name).toBe(enabled);
  }
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  const menu = page.getByRole("menu", { name: "Edit", exact: true });
  if (!enabled) {
    // A held navigation closes the drawing gate for the entire menu.
    expect(await menu.count()).toBe(0);
    return;
  }
  for (const name of ["Cut", "Copy"]) {
    expect(await menu.getByRole("menuitem", { name, exact: true }).getAttribute("aria-disabled"), name).toBeNull();
  }
  await page.keyboard.press("Escape");
}

test.each(["accepted", "refused"] as const)(
  "a %s checked Bar request cannot erase a newer draft or admit an edit while waiting",
  async (result) => {
    const window = await desk.open({ width: 1440, height: 900 });
    const { page } = window;
    const field = page.getByLabel("Bar", { exact: true });
    const bend = page.getByRole("button", { name: "Bend", exact: true });
    let release = () => {};
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    let edits = 0;
    try {
      await window.choose("longGuitar");
      await window.change("3");
      const original = await window.text();
      await expectNavigationTools(window, true);
      await page.route("**/session", async (route) => {
        const call = route.request().postDataJSON()?.call;
        if (call === "submit") edits += 1;
        if (call !== "read") return route.continue();
        await held;
        if (result === "accepted") await route.continue();
        else
          await route.fulfill({ json: { error: { reason: "invalidPage", message: "The checked page was refused." } } });
      });
      const requested = page.waitForRequest(
        (request) => new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "read",
      );
      await field.fill("17");
      await field.press("Enter");
      await requested;
      expect(await field.inputValue()).toBe("1");
      expect(await window.hasFocus()).toBe(true);
      await expectNavigationTools(window, false);
      await field.fill("6");
      await bend.evaluate((element: HTMLButtonElement) => element.click());
      expect(await page.getByRole("dialog", { name: "Bend", exact: true }).count()).toBe(0);
      release();
      await window.settle();
      expect(await window.text()).toMatch(result === "accepted" ? /^Bar 17,/u : /^Bar 1,/u);
      expect(await field.inputValue()).toBe("6");
      expect(await field.evaluate((element) => element === document.activeElement)).toBe(true);
      await page.getByRole("application", { name: "Score", exact: true }).focus();
      expect(await field.inputValue()).toBe(result === "accepted" ? "17" : "6");
      if (result === "refused") {
        expect(await window.message()).toBe("The checked page was refused.");
        expect(await window.text()).toBe(original);
        expect(await window.caretInSight()).toBe(true);
        await expectNavigationTools(window, true);
      }
      expect(edits).toBe(0);
    } finally {
      release();
      await page.unrouteAll({ behavior: "wait" });
      await page.close();
    }
  },
);

test("a refused navigation keeps tools blocked until the last queued read settles", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  const field = page.getByLabel("Bar", { exact: true });
  const active = page.getByRole("tablist", { name: "Open scores" }).getByRole("tab", { selected: true });
  const ghost = page.getByRole("button", { name: "Ghost note", exact: true });
  const refusal = "The first checked page was refused.";
  let releaseFirst = () => {};
  const first = new Promise<void>((resolve) => {
    releaseFirst = resolve;
  });
  let releaseLast = () => {};
  const last = new Promise<void>((resolve) => {
    releaseLast = resolve;
  });
  const reads: { session: string; caret: PageRequest["caret"] }[] = [];
  const submits: Intent[] = [];
  try {
    await window.choose("longGuitar");
    await window.goTo(33);
    const target = await window.change("7");
    if (target.reply.result !== "done" || target.reply.change.kind !== "edited") {
      throw new Error("Missing written target note.");
    }
    const note = target.reply.change.notes[0];
    expect(note).toBeTruthy();
    await window.goTo(1);
    const source = await window.change("3");
    const { session, revision } = source.page.score;
    const original = await window.text();
    expect(original).toMatch(/^Bar 1, beat 1, string 1: .*fret 3/u);
    expect(await active.getAttribute("data-document")).toBe(session);
    await expectNavigationTools(window, true);

    await page.route("**/session", async (route) => {
      const body = route.request().postDataJSON();
      if (body?.call === "submit") submits.push(body.intent);
      if (body?.call !== "read") return route.continue();
      const { session, page: request } = body as { session: string; page: PageRequest };
      reads.push({ session, caret: request.caret });
      if (request.caret && "number" in request.caret && request.caret.number === 17) {
        await first;
        await route.fulfill({ json: { error: { reason: "invalidPage", message: refusal } } });
      } else {
        await last;
        await route.continue();
      }
    });
    const firstRead = { session, caret: { number: 17, onset: "first" } };
    const lastRead = { session, caret: { number: 33, onset: "first" } };
    await field.fill("17");
    await field.press("Enter");
    await expect.poll(() => reads).toEqual([firstRead]);
    await expectNavigationTools(window, false);

    // Submit a second Bar navigation through the mounted field. The editor serializes the reads.
    await field.fill("33");
    await field.press("Enter");
    expect(await field.inputValue()).toBe("1");
    expect(reads).toEqual([firstRead]);
    releaseFirst();

    await expect.poll(() => reads).toEqual([firstRead, lastRead]);
    expect(await window.message()).toBe(refusal);
    expect(await window.text()).toBe(original);
    expect(await active.getAttribute("data-document")).toBe(session);
    expect(await window.caretInSight()).toBe(true);
    await expectNavigationTools(window, false);
    expect(submits).toEqual([]);

    releaseLast();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 33, beat 1, string 1: .*fret 7/u);
    expect(await active.getAttribute("data-document")).toBe(session);
    expect(await window.caretInSight()).toBe(true);
    await expectNavigationTools(window, true);
    expect(submits).toEqual([]);

    const [edited] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "submit",
      ),
      ghost.click(),
    ]);
    const result = (await edited.json()) as { ok?: Submitted };
    expect(result.ok?.reply.result).toBe("done");
    await window.settle();
    expect(submits).toEqual([
      expect.objectContaining({
        session,
        expected: revision,
        action: { do: "edit", edits: [{ do: "setArticulation", articulation: "ghost", note, enabled: true }] },
      }),
    ]);
    expect(await ghost.getAttribute("aria-pressed")).toBe("true");
    expect(await window.text()).toMatch(/^Bar 33, beat 1, string 1: .*fret 7/u);
    expect(window.complaints).toEqual([]);
  } finally {
    releaseFirst();
    releaseLast();
    await page.unrouteAll({ behavior: "wait" });
    await page.close();
  }
});

test("an abandoned Bar draft resets only when independent navigation changes the caret bar", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const field = page.getByLabel("Bar", { exact: true });
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    await field.fill("6");
    await sheet.focus();
    await window.press("ArrowRight");
    expect(await window.text()).toMatch(/^Bar 1, beat 2,/u);
    expect(await field.inputValue()).toBe("6");
    await page.getByRole("button", { name: "Next bar", exact: true }).click();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 2, beat 1,/u);
    expect(await field.inputValue()).toBe("2");
    expect(await window.hasFocus()).toBe(true);
  } finally {
    await page.close();
  }
});

test("a finished beat drag does not consume the next pointer page button", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    for (const [label, bar] of [
      ["Later bars", 17],
      ["Earlier bars", 4],
    ] as const) {
      if (bar === 4) await window.change("3");
      const button = page.getByRole("button", { name: label, exact: true });
      await sheet.evaluate((element) => element.scrollTo(0, 0));
      const [fret] = await window.frets();
      if (!fret) throw new Error("Missing drag source fret.");
      await page.mouse.move(fret.x, fret.y);
      await page.mouse.down();
      await page.mouse.move(fret.x + 20, fret.y);
      await page.mouse.move(100, 10, { steps: 8 });
      expect(await sheet.evaluate((element) => element.contains(document.elementFromPoint(100, 10)))).toBe(false);
      await page.mouse.up();
      await window.settle();
      await button.scrollIntoViewIfNeeded();
      const box = await button.boundingBox();
      if (!box) throw new Error("Missing page button.");
      const at = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
      expect(await button.evaluate((element, { x, y }) => element.contains(document.elementFromPoint(x, y)), at)).toBe(
        true,
      );
      await page.mouse.click(at.x, at.y);
      await window.settle();
      expect(await window.text()).toMatch(new RegExp(`^Bar ${bar},`, "u"));
      expect(await window.hasFocus()).toBe(true);
    }

    await window.change("0");
    const [fret] = await window.frets();
    if (!fret) throw new Error("Missing fingering drag source.");
    await page.mouse.move(fret.x, fret.y);
    await page.mouse.down();
    await page.mouse.move(fret.x + 20, fret.y);
    await sheet.dispatchEvent("pointercancel", { pointerId: 1, pointerType: "mouse", isPrimary: true });
    await page.mouse.move(100, 10, { steps: 8 });
    await page.mouse.up();
    await window.press(window.shortcuts.staff, "d");
    await page.getByRole("option", { name: "String 3, fret 7", exact: true }).click();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 4, beat 1, at D5: D5, .*string 3 fret 7/u);
    expect(await window.hasFocus()).toBe(true);
  } finally {
    await page.close();
  }
});

test.concurrent("the tools and the bar field do what they say", async () => {
  const window = await desk.open();
  const use = async (name: string) => {
    await window.page.getByRole("button", { name, exact: true }).click();
    await window.settle();
  };
  await window.press("0");
  await use("Dotted");
  expect(await window.text()).toContain("dotted quarter");
  await use("Larger");
  expect(await window.size()).toBe("125 %");
  await window.press(window.shortcuts.zoomOut, window.shortcuts.zoomOut);
  expect(await window.size()).toBe("80 %");
  await window.press(window.shortcuts.resetZoom);
  expect(await window.size()).toBe("100 %");
  const input = window.page.getByLabel("Bar", { exact: true });
  for (const [typed, bar] of [
    ["6", 6],
    ["99", 8],
    ["99", 8],
    ["8", 8],
    ["", 8],
    ["  ", 8],
    ["x", 8],
    ["2.5", 8],
    ["0", 1],
    ["3", 3],
  ] as const) {
    await window.goTo(typed);
    expect(await window.text(), `"${typed}"`).toMatch(new RegExp(`^Bar ${bar},`));
    expect(await window.hasFocus()).toBe(true);
    expect(await input.inputValue(), `"${typed}"`).toBe(String(bar));
  }
});

describe("with a slow renderer", () => {
  const open = async () => {
    const window = await desk.open({ path: "test/chrome/slow.html" });
    /** Finishes one layout, counted from the first. */
    const finish = async (index: number, error?: string) => {
      await window.page.evaluate(([index, error]) => globalThis.window.layouts[index]?.(error), [
        index,
        error,
      ] as const);
      await window.settle();
    };
    const asked = () => window.page.evaluate(() => globalThis.window.layouts.length);
    await finish(0);
    expect(await asked()).toBe(1);
    return { window, finish, asked };
  };

  test.concurrent("the marks wait for their drawing, and an old drawing never appears", async () => {
    const { window, finish, asked } = await open();
    await window.press("ArrowRight", "ArrowRight");
    expect(await window.text()).toContain("beat 3, string 1");
    const [oldTarget] = await window.marks("caret");
    await window.press("ArrowLeft", "ArrowLeft");
    const [start] = await window.marks("caret");
    await window.press("7", "ArrowRight", "5");
    expect(await asked()).toBe(3);
    // The music went on, but the page still shows the empty bar and its caret.
    expect(await window.text()).toContain("string 1 fret 5");
    expect(await window.marks("caret")).toEqual([start]);
    expect(await window.marks("selection")).toEqual([]);
    // A click on the old drawing would mean something else by now.
    await window.click(oldTarget);
    expect(await window.text()).toContain("beat 2, string 1");
    await finish(2);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["7", "5"]);
    const [caret] = await window.marks("caret");
    await finish(1);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["7", "5"]);
    expect(await window.marks("caret")).toEqual([caret]);
  });

  test.concurrent("a failure stays on the page until a newer drawing is there", async () => {
    const { window, finish } = await open();
    const failure = window.page.locator(".failure");
    await window.press("7", "ArrowRight", "5");
    await finish(2, "no room");
    expect(await failure.innerText()).toContain("no room");
    await finish(1);
    expect(await failure.innerText()).toContain("no room");
    await window.press("8");
    await finish(3);
    expect(await failure.count()).toBe(0);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["7", "8"]);
  });

  test.concurrent("the last bar can receive a new note only after its layout is painted", async ({ expect }) => {
    const { window, finish, asked } = await open();
    await window.choose("longGuitar");
    await finish(1);
    let submissions = 0;
    window.page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") submissions += 1;
    });

    await window.press(window.shortcuts.lastBar);
    expect(await asked()).toBe(3);
    const unedited = await window.text();
    expect(unedited).toMatch(/^Bar 256, beat 1,/);
    expect(await window.caretInSight()).toBe(false);
    await window.press("7");
    expect(submissions).toBe(0);
    expect(await window.text()).toBe(unedited);

    await finish(2);
    await expect.poll(() => window.caretInSight()).toBe(true);
    expect(submissions).toBe(0);
    await window.change("7");
    expect(submissions).toBe(1);
    await finish(3);
    expect(await window.text()).toBe("Bar 256, beat 1, string 1: B5, sounds B4, string 1 fret 7, quarter");
    expect(await window.caretInSight()).toBe(true);
    expect(window.complaints).toEqual([]);
  });
});

test.concurrent("the caret stays in sight in a long score, at the end and after every change of size", async ({
  expect,
}) => {
  const window = await desk.open();
  await window.choose("longGuitar");
  await window.press(window.shortcuts.lastBar);
  expect(await window.text()).toMatch(/^Bar 256, beat 1,/);
  await expect.poll(() => window.caretInSight()).toBe(true);
  await window.press("7");
  expect(await window.text()).toBe("Bar 256, beat 1, string 1: B5, sounds B4, string 1 fret 7, quarter");
  expect(await window.caretInSight()).toBe(true);
  for (const [width, height] of [
    [700, 500],
    [1700, 420],
    [1360, 820],
  ] as const) {
    await window.page.setViewportSize({ width, height });
    await window.settle();
    expect(await window.caretInSight(), `${width} by ${height}`).toBe(true);
    await window.press(window.shortcuts.zoomIn, window.shortcuts.zoomIn);
    expect(await window.caretInSight(), `${width} by ${height}, larger`).toBe(true);
    await window.press(window.shortcuts.resetZoom);
  }
  await window.press(window.shortcuts.firstBar);
  expect(await window.caretInSight()).toBe(true);
  // The caret comes from above, so its line stands at the lower edge of the window. Now this edge moves up.
  await window.press(...Array.from({ length: 12 }, () => window.shortcuts.nextBar));
  await window.page.setViewportSize({ width: 1360, height: 560 });
  await window.settle();
  expect(await window.caretInSight()).toBe(true);
  // Half a window further on, the caret is still there.
  await window.press(...Array.from({ length: 7 }, () => window.shortcuts.nextBar));
  expect(await window.text()).toMatch(/^Bar 20,/);
  expect(await window.caretInSight()).toBe(true);
});

test.concurrent("a riff with a rest, a chord, other lengths and frets 2 and 12 needs only the keyboard", async () => {
  const window = await desk.open();
  const beat1 = ["0", "ArrowRight"];
  const rest = ["r", "ArrowRight"];
  const chord = ["0", "ArrowDown", "0", "ArrowUp", "ArrowRight"];
  const eighths = ["-", "2", "ArrowRight", "1", "2"];
  await window.press(...beat1, ...rest, ...chord, ...eighths);
  expect(await window.text()).toBe("Bar 1, beat 4 1/2, string 1: E6, sounds E5, string 1 fret 12, eighth");
  expect((await window.frets()).map(({ text }) => text)).toEqual(["0", "0", "0", "2", "12"]);
  expect(await window.heads()).toHaveLength(5);
  // The two digits were one step.
  await window.press(window.shortcuts.undo);
  expect((await window.frets()).map(({ text }) => text)).toEqual(["0", "0", "0", "2"]);
  expect(await window.hasFocus()).toBe(true);
});

test.concurrent("Tab reaches every region in a named order and skips disabled controls", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  await window.change("0");
  await window.press("ArrowRight");
  await window.change("0");
  await window.press("ArrowLeft");
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const transport = page.getByRole("region", { name: "MIDI preview" });
  const library = button("Project library, Unsaved score");
  const inspector = page.getByRole("complementary", { name: "Inspector" });
  const track = inspector.getByRole("tab", { name: "Track" });
  const song = inspector.getByRole("tab", { name: "Song" });
  const panel = inspector.getByRole("tabpanel", { name: "Track" });
  const tuning = panel.locator("summary").filter({ hasText: /^Tuning$/ });
  const caret = panel.locator("summary").filter({ hasText: /^Caret$/ });
  const sheet = page.getByRole("application", { name: "Score", exact: true });
  const linkedCaret = await window.text();
  let submissions = 0;
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") submissions++;
  });

  expect(await button("Redo").isDisabled()).toBe(true);
  for (const name of ["First bar", "Previous bar"]) {
    expect(await transport.getByRole("button", { name, exact: true }).isDisabled()).toBe(true);
  }
  expect(await button("String above").isDisabled()).toBe(true);
  expect(await button("Add chord tone").isDisabled()).toBe(true);
  expect(await button("Tie").isEnabled()).toBe(true);
  expect(await button("Voice 1").isDisabled()).toBe(true);
  expect(await button("Natural harmonic").isDisabled()).toBe(true);
  expect(await button("Artificial harmonic").isDisabled()).toBe(true);
  expect(await button("Downstroke").isDisabled()).toBe(true);

  const first = [
    track,
    panel,
    button("Track actions"),
    tuning,
    button("Edit capo"),
    caret,
    button("Add guitar"),
    button("Last bar in the score"),
    button("Track actions for Guitar"),
    button("Mute track 1 (Guitar)"),
    button("Solo track 1 (Guitar)"),
    page.getByRole("slider", { name: "Preview volume for track 1 (Guitar)", exact: true }),
    button("Reset preview volume for track 1 (Guitar)"),
    page.getByRole("slider", { name: "Preview pan for track 1 (Guitar)", exact: true }),
    button("Reset preview pan for track 1 (Guitar)"),
    button("Go to bar 1"),
    button("Mute preview"),
    page.getByRole("slider", { name: "Preview volume", exact: true }),
    page.getByLabel("Bar", { exact: true }),
    page.locator("body"),
  ];
  const backToScore = [
    ...[
      "Edit",
      "Bar",
      "Editing palette",
      "Global view",
      "Inspector",
      "Smaller",
      "Size of the score",
      "Larger",
      "Fixed page width",
      "Undo",
    ].map(button),
    ...["Play MIDI preview", "Next bar", "Count-in", "Metronome", "Loop bar"].map((name) =>
      transport.getByRole("button", { name, exact: true }),
    ),
    transport.getByRole("combobox", { name: "Preview speed", exact: true }),
    page.getByRole("tablist", { name: "Open scores", exact: true }).getByRole("tab", { selected: true }),
    button("New score"),
    page.getByRole("combobox", { name: "Open a score" }),
    button("Import score…"),
    button("Save project"),
    library,
    ...[
      "Voice 2",
      "Voice 3",
      "Voice 4",
      "Staff input",
      "TAB input",
      "Clef",
      "Key signature",
      "Time signature",
      "Repeat start",
      "Repeat end",
      "Alternate ending",
      "Whole",
      "Half",
      "Quarter",
      "Eighth",
      "Sixteenth",
      "Thirty-second",
      "Sixty-fourth",
      "Rest",
      "Dotted",
      "Double-dotted",
      "Triplet",
      "128th",
      "Longer note length",
      "Shorter note length",
      "Tie",
      "Raise semitone",
      "Lower semitone",
      "String below",
      "Same pitch on string below",
      "Delete note or rest",
      "Pianississimo",
      "Pianissimo",
      "Piano",
      "Mezzo-piano",
      "Mezzo-forte",
      "Forte",
      "Fortissimo",
      "Fortississimo",
      "Let ring",
      "Palm mute",
      "Dead note",
      "Staccato",
      "Accent",
      "Heavy accent",
      "Tenuto",
      "Slight vibrato",
      "Wide vibrato",
      "Slight tremolo-bar vibrato",
      "Wide tremolo-bar vibrato",
      "Ghost note",
      "Tremolo picking, eighths",
      "Tremolo picking, sixteenths",
      "Tremolo picking, thirty-seconds",
      "Section marker",
      "Next beat",
      "Next measure",
    ].map(button),
    sheet,
  ];
  for (const [step, target] of [...first, ...backToScore].entries()) {
    await window.press("Tab");
    expect(
      await target.evaluate((element) => element === document.activeElement),
      `Tab ${step + 1} expected ${target}`,
    ).toBe(true);
  }
  expect(await window.hasFocus()).toBe(true);
  expect(await window.text()).toBe(linkedCaret);
  expect(await window.boxes("selection")).toHaveLength(2);
  expect(submissions).toBe(0);

  // The tabs have one tab stop. Arrows select a page, Tab enters its content, and Shift+Tab returns.
  await window.press("Tab", "ArrowRight");
  expect(await song.getAttribute("aria-selected")).toBe("true");
  expect(await track.getAttribute("tabindex")).toBe("-1");
  expect(await song.evaluate((tab) => tab === document.activeElement)).toBe(true);
  const songPanel = inspector.getByRole("tabpanel", { name: "Song" });
  await window.press("Tab");
  expect(await songPanel.evaluate((element) => element === document.activeElement)).toBe(true);
  await window.press("Tab");
  const songInformation = songPanel.getByRole("button", { name: "Edit song information" });
  expect(await songInformation.evaluate((element) => element === document.activeElement)).toBe(true);
  const exportScore = songPanel.getByRole("button", { name: "Export score…", exact: true });
  const scoreSummary = songPanel.locator("summary").filter({ hasText: /^Score$/ });
  const positionSummary = songPanel.locator("summary").filter({ hasText: /^Position$/ });
  expect(await exportScore.isEnabled()).toBe(true);
  for (const target of [exportScore, scoreSummary, positionSummary]) {
    await window.press("Tab");
    expect(await target.evaluate((element) => element === document.activeElement), `Tab expected ${target}`).toBe(true);
  }
  for (const target of [scoreSummary, exportScore, songInformation, songPanel, song]) {
    await window.press("Shift+Tab");
    expect(await target.evaluate((element) => element === document.activeElement), `Shift+Tab expected ${target}`).toBe(
      true,
    );
  }
  await window.press("End", "Tab", "Tab", "Tab", "Space");
  expect(await tuning.evaluate((summary) => summary === document.activeElement)).toBe(true);
  expect(await tuning.evaluate((summary) => summary.closest("details")?.open)).toBe(false);
  await window.press("Space");
  expect(await tuning.evaluate((summary) => summary.closest("details")?.open)).toBe(true);

  // The library has a reachable close control and Escape hands the keyboard back to its trigger.
  await library.focus();
  await window.press("Enter");
  expect(await library.getAttribute("aria-expanded")).toBe("true");
  await window.press("Tab");
  expect(await button("Hide project library").evaluate((element) => element === document.activeElement)).toBe(true);
  await window.press("Escape");
  expect(await library.getAttribute("aria-expanded")).toBe("false");
  expect(await library.evaluate((element) => element === document.activeElement)).toBe(true);
  for (const byKeyboard of [true, false]) {
    await library.click();
    const hide = button("Hide project library");
    if (byKeyboard) await hide.press("Enter");
    else await hide.click();
    expect(await library.getAttribute("aria-expanded")).toBe("false");
    expect(await library.evaluate((element) => element === document.activeElement)).toBe(true);
  }
  await library.click();
  await library.evaluate((element: HTMLButtonElement) => {
    element.disabled = true;
  });
  await button("Hide project library").press("Enter");
  expect(await window.hasFocus()).toBe(true);
  await library.evaluate((element: HTMLButtonElement) => {
    element.disabled = false;
  });
  expect(await window.text()).toContain("string 1 fret 0");
  await sheet.focus();
  await window.press("r");
  expect(await window.text()).toContain("rest");
  for (const label of [
    "Tie",
    "Remove tie from previous note",
    "Let ring",
    "Palm mute",
    "Dead note",
    "Staccato",
    "Accent",
    "Heavy accent",
    "Tenuto",
    "Slight vibrato",
    "Wide vibrato",
    "Slight tremolo-bar vibrato",
    "Wide tremolo-bar vibrato",
  ]) {
    expect(await button(label).isDisabled()).toBe(true);
  }
  await button("Delete note or rest").focus();
  await window.press("Tab");
  expect(await button("Section marker").evaluate((control) => control === document.activeElement)).toBe(true);
  await window.press("Tab");
  expect(await button("Next beat").evaluate((control) => control === document.activeElement)).toBe(true);
  expect(window.complaints).toEqual([]);
});

test.concurrent("a click beside the controls leaves the keyboard with the score", async () => {
  const window = await desk.open();
  for (const bar of ["header.bar", "footer.bar"]) {
    const points = await window.blankPoints(bar);
    const point = points[Math.floor(points.length / 2)];
    if (!point) throw new Error(`there is no exposed background in ${bar}`);
    for (const button of ["left", "right"] as const) {
      await window.page.mouse.click(point.x, point.y, { button });
      expect(await window.hasFocus(), `${button} button on the ${bar}`).toBe(true);
    }
  }
  await window.press("7");
  expect(await window.text()).toContain("string 1 fret 7");
});

test.concurrent("no instrument without frets shows a TAB", async () => {
  const window = await desk.open();
  expect((await window.tabClefs()).length).toBeGreaterThan(0);
  for (const score of ["piano", "percussion", "clarinet"]) {
    await window.choose(score);
    expect((await window.heads()).length, score).toBeGreaterThan(0);
    expect(await window.tabClefs(), score).toEqual([]);
    expect(await window.frets(), score).toEqual([]);
  }
  expect(await window.text()).toBe("Bar 1, beat 1, at C4: C4, sounds B♭3, quarter");
  expect(window.complaints).toEqual([]);
});

test.concurrent("simulated meters and a waveform disturb neither the entry nor the selection", async () => {
  const window = await desk.open();
  await window.page.evaluate(moveMeters);
  for (const [index, fret] of ["0", "3", "5", "7", "8", "7", "5", "3"].entries()) {
    if (index > 0) await window.press("ArrowRight");
    await window.press(fret);
    expect(await window.text()).toContain(`string 1 fret ${fret}, quarter`);
    expect(await window.marks("selection")).toHaveLength(2);
  }
  expect(await window.heads()).toHaveLength(8);
  const frames = await window.page.locator("canvas").getAttribute("data-frames");
  expect(Number(frames)).toBeGreaterThan(20);
  expect(window.complaints).toEqual([]);
});
