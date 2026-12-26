import { afterAll, beforeAll, expect, test } from "vitest";
import type { Intent, PageRequest } from "../src/session/protocol.ts";
import { Desk, type Window as TestWindow } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

declare global {
  interface Window {
    followClock: {
      frame: (frame: number) => number;
      reads: () => number;
    };
  }
}

async function silentClock(window: TestWindow) {
  await window.page.evaluate(() => {
    let frame = 0;
    let reads = 0;
    const noop = () => {};
    class SilentOutput {
      readonly sampleRate = 48_000;
      readonly destination = {};
      state = "suspended";

      constructor() {
        frame = 0;
      }

      get currentTime() {
        reads += 1;
        return frame / this.sampleRate;
      }

      async resume() {
        this.state = "running";
      }

      async close() {
        this.state = "closed";
      }

      createChannelMerger() {
        return { connect() {}, disconnect() {} };
      }

      createGain() {
        return {
          connect: noop,
          disconnect: noop,
          gain: {
            value: 0,
            cancelScheduledValues: noop,
            setValueAtTime: noop,
            linearRampToValueAtTime: noop,
            exponentialRampToValueAtTime: noop,
          },
        };
      }

      createOscillator() {
        return { frequency: { value: 0 }, connect: noop, disconnect: noop, start: noop, stop: noop };
      }
    }

    globalThis.window.followClock = {
      frame: (next) => {
        frame = next;
        return reads;
      },
      reads: () => reads,
    };
    Object.defineProperty(globalThis, "AudioContext", { value: SilentOutput });
  });
}

async function clockAt(window: TestWindow, frame: number) {
  const prior = await window.page.evaluate((frame) => globalThis.window.followClock.frame(frame), frame);
  await window.page.waitForFunction((prior) => globalThis.window.followClock.reads() > prior, prior);
}

async function advance(window: TestWindow, from: number, through: number) {
  // The scheduler looks 4,800 frames ahead. Let it run before each next increment.
  for (let frame = from + 3600; frame < through; frame += 3600) await clockAt(window, frame);
  await clockAt(window, through);
}

async function finishLayout(window: TestWindow) {
  await window.page.waitForFunction(() => globalThis.window.layouts.length > 0);
  await window.page.evaluate(() => {
    for (const complete of globalThis.window.layouts.splice(0).reverse()) complete();
  });
}

function trackCalls(window: TestWindow) {
  const reads: PageRequest[] = [];
  const writes: Intent[] = [];
  let previews = 0;
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const body = request.postDataJSON();
    if (body?.call === "read") reads.push(body.page);
    if (body?.call === "submit") writes.push(body.intent);
    if (body?.call === "preview") previews += 1;
  });
  return { reads, writes, previews: () => previews };
}

async function linkedInkInView(window: TestWindow, wholeCredit = true) {
  const line = window.page.locator(".playback-page .score-playhead");
  await line.waitFor({ state: "visible" });
  expect(await window.isInSight("score-playhead")).toBe(true);
  expect(await window.page.getByText("Playback view · Read only", { exact: true }).isVisible()).toBe(true);
  expect(await window.page.getByRole("button", { name: "Return to editing", exact: true }).isVisible()).toBe(true);
  const hits = await line.evaluate((mark) => {
    const bounds = ({ left, top, right, bottom }: DOMRectReadOnly) => ({ left, top, right, bottom });
    const box = mark.getBoundingClientRect();
    const drawing = document.querySelector(".playback-drawing");
    if (!drawing) throw new Error("The playback drawing is absent.");
    const glyphs = Array.from(drawing.querySelectorAll("text")).flatMap((text) => {
      const matrix = text.getScreenCTM();
      const content = text.textContent ?? "";
      if (!matrix || !/^([0-9]+|[\uE0A2-\uE0A4\uE0A9])$/.test(content)) return [];
      const start = text.getStartPositionOfChar(0).matrixTransform(matrix);
      const end = text.getEndPositionOfChar(text.getNumberOfChars() - 1).matrixTransform(matrix);
      const x = (start.x + end.x) / 2;
      if (Math.abs(x - box.left) > 3 || start.y <= box.top || start.y >= box.bottom) return [];
      return [{ content, x, y: start.y, box: bounds(text.getBoundingClientRect()) }];
    });
    const head = glyphs.find(({ content }) => /^[\uE0A2-\uE0A4\uE0A9]$/.test(content));
    const tab = glyphs.find(({ content }) => content === "3");

    // The alphaTab credit is the curved lettering in the first system's gray outline path.
    const attribution = [...drawing.querySelectorAll<SVGPathElement>('path[fill="#A5A5A5"]')].find(
      (path) => (path.getAttribute("d")?.length ?? 0) >= 5000,
    );
    const matrix = attribution?.getScreenCTM();
    if (!attribution || !matrix) throw new Error("The alphaTab credit is absent.");
    const coordinates = [...(attribution.getAttribute("d") ?? "").matchAll(/C([^A-Za-z]+)/g)].flatMap(([, points]) =>
      (points ?? "").trim().split(/[ ,]+/).map(Number),
    );
    const letters = coordinates.flatMap((x, index) =>
      index % 2 === 0 ? [new DOMPoint(x, coordinates[index + 1]).matrixTransform(matrix)] : [],
    );
    const credit = {
      left: Math.min(...letters.map(({ x }) => x)),
      right: Math.max(...letters.map(({ x }) => x)),
      top: Math.min(...letters.map(({ y }) => y)),
      bottom: Math.max(...letters.map(({ y }) => y)),
    };
    const status = document.querySelector(".follow-notice [role=status]");
    const button = document.querySelector(".follow-notice button");
    if (!status || !button) throw new Error("The playback notice or Return to editing button is absent.");
    const returnBox = button.getBoundingClientRect();
    const hit = document.elementFromPoint(returnBox.x + returnBox.width / 2, returnBox.y + returnBox.height / 2);
    return {
      head,
      tab,
      credit,
      status: bounds(status.getBoundingClientRect()),
      button: bounds(returnBox),
      hit: hit === button,
    };
  });
  expect(hits.head?.y).toBeLessThan(hits.tab?.y ?? 0);
  if (!hits.head || !hits.tab) throw new Error("The projected opening note or fret is absent.");
  const { x, y, width, height } = await window.sheetClient();
  const clipToSheet = ({ left, top, right, bottom }: typeof hits.credit) => ({
    left: Math.max(left, x),
    top: Math.max(top, y),
    right: Math.min(right, x + width),
    bottom: Math.min(bottom, y + height),
  });
  const credit = clipToSheet(hits.credit);
  expect(credit.right - credit.left).toBeGreaterThan(0);
  expect(credit.bottom - credit.top).toBeGreaterThan(0);
  if (wholeCredit) expect(credit).toEqual(hits.credit);
  const viewport = window.page.viewportSize();
  if (!viewport) throw new Error("The test viewport is absent.");
  for (const [label, box] of Object.entries({ status: hits.status, button: hits.button })) {
    expect(box.right - box.left, label).toBeGreaterThan(0);
    expect(box.bottom - box.top, label).toBeGreaterThan(0);
    expect(box.left, label).toBeGreaterThanOrEqual(0);
    expect(box.right, label).toBeLessThanOrEqual(viewport.width);
    expect(box.top, label).toBeGreaterThanOrEqual(0);
    expect(box.bottom, label).toBeLessThanOrEqual(viewport.height);
  }
  expect(hits.hit).toBe(true);
  const inkInView = { credit, note: clipToSheet(hits.head.box), tab: clipToSheet(hits.tab.box) };
  for (const [control, overlay] of Object.entries({ status: hits.status, button: hits.button })) {
    for (const [label, ink] of Object.entries(inkInView)) {
      const intersects =
        ink.left < overlay.right && ink.right > overlay.left && ink.top < overlay.bottom && ink.bottom > overlay.top;
      expect(intersects, `${control} overlaps ${label}`).toBe(false);
    }
  }
  return hits.tab;
}

test.each(["Return", "Stop"])("small manual scroll keeps playback ink clear before %s", async (exit) => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    await window.choose("longGuitar");
    await window.goTo(16);
    await window.settle();
    const sheet = page.getByRole("application", { name: "Score" });
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const scroll = () => sheet.evaluate(({ scrollLeft, scrollTop }) => ({ scrollLeft, scrollTop }));
    await sheet.focus();
    const caret = await window.text();
    const natural = await scroll();
    await sheet.evaluate((sheet) => {
      sheet.scrollTop += 20;
    });
    await window.settle();
    const editorScroll = await scroll();
    expect(editorScroll.scrollTop - natural.scrollTop).toBe(20);
    expect(await window.text()).toBe(caret);
    expect(await window.caretInSight()).toBe(true);
    const editorViewport = await window.sheetClient();
    await silentClock(window);
    await page.keyboard.press("Space");
    await page.locator('.playing-measure[data-bar="16"]').waitFor();
    await advance(window, 0, 97_440);
    const fret = await linkedInkInView(window);
    expect((await window.sheetClient()).height).toBeLessThan(editorViewport.height);
    expect((await scroll()).scrollTop).toBe(0);

    await page.mouse.move(fret.x, fret.y);
    await page.mouse.wheel(0, 10);
    await expect.poll(async () => (await scroll()).scrollTop).toBe(10);
    await expect.poll(() => button("Follow playback").getAttribute("aria-pressed")).toBe("false");
    await linkedInkInView(window);

    await page.mouse.wheel(0, 25);
    await expect.poll(async () => (await scroll()).scrollTop).toBe(35);
    await linkedInkInView(window, false);

    if (exit === "Return") await button("Return to editing").click();
    else await page.keyboard.press("Space");
    const expectRestored = async () => {
      expect(await window.sheetClient()).toEqual(editorViewport);
      expect(await scroll()).toEqual(editorScroll);
      expect(await window.text()).toBe(caret);
      expect(await window.caretInSight()).toBe(true);
      expect(await window.hasFocus()).toBe(true);
    };
    await expectRestored();
    await window.settle();
    await expectRestored();
    if (exit === "Return") await page.keyboard.press("Space");
    await button("Play MIDI preview").waitFor();
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a delayed real page at 17 protects the editing target, repaints at new sizes and returns on Stop", async () => {
  const window = await desk.open({ width: 1440, height: 900, path: "test/chrome/slow.html" });
  const { page } = window;
  let releaseRead: () => void = () => {};
  try {
    await finishLayout(window);
    await window.choose("longGuitar");
    await finishLayout(window);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const sheet = page.getByRole("application", { name: "Score" });
    await sheet.focus();

    // Give Undo a real earlier edit so a hidden shortcut would be observable.
    const seed = await window.change("r");
    await finishLayout(window);
    const seedPage = seed.page;
    const measure = seedPage.score.measures.find(({ number }) => number === 16)?.measure;
    const firstCell = seedPage.score.parts[0]?.staves[0]?.bars.find((bar) => bar.measure === measure)?.voices[0]
      ?.cells[0];
    if (!measure || firstCell?.kind !== "notes" || firstCell.onset !== "0")
      throw new Error("Missing the opening note of the editing bar.");
    await window.goTo(16);
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 16, beat 1,/);
    expect(await button("Undo").isEnabled()).toBe(true);
    expect(await window.caretInSight()).toBe(true);
    const caret = await window.text();
    const target = await page.locator(".bar-action-target").innerText();
    const scroll = () => sheet.evaluate(({ scrollLeft, scrollTop }) => [scrollLeft, scrollTop]);
    const originalScroll = await scroll();
    const installed = await page.locator(".drawing > div").elementHandle();
    const calls = trackCalls(window);
    let hold = true;
    await page.route("**/session", async (route) => {
      const call = route.request().postDataJSON();
      if (!hold || call?.call !== "read" || call.page?.first !== 17) {
        await route.continue();
        return;
      }
      hold = false;
      const real = await route.fetch();
      await new Promise<void>((resolve) => {
        releaseRead = resolve;
      });
      await route.fulfill({ response: real });
    });

    await silentClock(window);
    await page.keyboard.press("Space");
    const tint = page.locator(".playing-measure");
    await tint.and(page.locator('[data-bar="16"]')).waitFor({ state: "visible" });
    await advance(window, 0, 97_439);
    expect(await tint.getAttribute("data-bar")).toBe("16");
    expect(await window.isInSight("score-playhead")).toBe(true);
    expect(calls.reads).toEqual([]);

    await clockAt(window, 97_440);
    await page.getByText("Loading playback page…", { exact: true }).waitFor();
    expect(await tint.count()).toBe(0);
    expect(await page.locator(".score-playhead").count()).toBe(0);
    expect(await button("Stop MIDI preview").isEnabled()).toBe(true);
    expect(await button("Undo").isDisabled()).toBe(true);
    expect(await button("Edit").isDisabled()).toBe(true);
    expect(await button("Bar").isDisabled()).toBe(true);
    expect(await button("Rest").isDisabled()).toBe(true);

    // Every event targets the mounted score while the Rust response is still held.
    for (const key of ["2", "Enter", "Control+z", "Control+x", "Control+v", "Delete", "r"]) {
      await page.keyboard.press(key);
    }
    expect(await window.text()).toBe(caret);
    expect(await page.locator(".bar-action-target").innerText()).toBe(target);
    expect(calls.reads).toEqual([expect.objectContaining({ first: 17, count: 16 })]);
    expect(calls.writes).toEqual([]);

    releaseRead();
    await page.waitForFunction(() => globalThis.window.layouts.length > 0);
    expect(await tint.count()).toBe(0);
    await button("Larger").click();
    // Complete the new editing layout and the retired playback layout, then its successor.
    await finishLayout(window);
    await finishLayout(window);
    const fret = await linkedInkInView(window);
    expect(await tint.getAttribute("data-bar")).toBe("17");
    expect(await button("Follow playback").getAttribute("aria-pressed")).toBe("true");
    await page.keyboard.down("r");
    await page.mouse.click(fret.x, fret.y);
    await expect.poll(() => button("Follow playback").getAttribute("aria-pressed")).toBe("false");
    expect(await page.locator(".playback-page").isVisible()).toBe(false);
    expect(await window.text()).toBe(caret);
    expect(await window.hasFocus()).toBe(true);
    await page.keyboard.down("r");
    await window.settle();
    expect(calls.writes).toEqual([]);
    await page.keyboard.up("r");

    await button("Follow playback").click();
    await finishLayout(window);
    await linkedInkInView(window);
    await page.setViewportSize({ width: 960, height: 820 });
    await page.waitForFunction(() => globalThis.window.layouts.length >= 1);
    await finishLayout(window);
    // The resized editor and passive stage can request their layouts in either order.
    if (!(await page.locator(".playback-page .score-playhead").isVisible())) {
      await page.waitForFunction(
        () => globalThis.window.layouts.length > 0 || Boolean(document.querySelector(".playback-page .score-playhead")),
      );
      await page.evaluate(() => {
        for (const complete of globalThis.window.layouts.splice(0)) complete();
      });
    }
    const narrow = await linkedInkInView(window);
    await page.mouse.move(narrow.x, narrow.y);
    await page.mouse.wheel(0, 180);
    await expect.poll(() => button("Follow playback").getAttribute("aria-pressed")).toBe("false");
    expect(await page.locator(".playback-page").isVisible()).toBe(true);
    expect(await window.text()).toBe(caret);
    expect(calls.reads.map(({ first, count }) => [first, count])).toEqual([
      [17, 16],
      [17, 16],
    ]);
    expect(calls.previews()).toBe(1);
    expect(calls.writes).toEqual([]);

    await page.keyboard.press("Space");
    await button("Play MIDI preview").waitFor();
    await window.settle();
    expect(await window.text()).toBe(caret);
    expect(await window.caretInSight()).toBe(true);
    expect(await window.hasFocus()).toBe(true);
    expect(await page.locator(".playback-page").isVisible()).toBe(false);
    expect(await tint.count()).toBe(0);
    expect(await button("Undo").isEnabled()).toBe(true);
    // The resize invalidated the old scroll and drawing. The editor reveals the restored caret.
    expect(await page.locator(".drawing > div").evaluate((node, first) => node === first, installed)).toBe(false);
    expect(originalScroll[1]).toBeGreaterThan(0);

    const edit = await window.change("r");
    expect(edit.reply.result).toBe("done");
    expect(calls.writes).toHaveLength(1);
    expect(calls.writes[0]?.expected).toBe(seedPage.score.revision);
    expect(calls.writes[0]?.action).toEqual({
      do: "edit",
      edits: [
        { do: "deleteEvent", event: firstCell.event },
        {
          do: "insertRest",
          at: { staff: seedPage.staff, voice: seedPage.voice, measure, onset: "0" },
          value: firstCell.value,
        },
      ],
    });
    const newCell = edit.page.score.parts[0]?.staves[0]?.bars.find((bar) => bar.measure === measure)?.voices[0]
      ?.cells[0];
    expect(newCell).toMatchObject({ kind: "rest", onset: "0", value: firstCell.value });
    await finishLayout(window);
    expect(window.complaints).toEqual([]);
  } finally {
    releaseRead();
    await page.close();
  }
});

test("Stop retires a held final window and replay shows the active silent guitar", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  let releaseRead: () => void = () => {};
  try {
    await window.choose("guitarDuo");
    await window.goTo(16);
    await silentClock(window);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const score = page.getByRole("application", { name: "Score" });
    const caret = await window.text();
    const scroll = () => score.evaluate(({ scrollLeft, scrollTop }) => [scrollLeft, scrollTop]);
    const original = await scroll();
    const calls = trackCalls(window);
    let hold = true;
    await page.route("**/session", async (route) => {
      const call = route.request().postDataJSON();
      if (!hold || call?.call !== "read" || call.page?.first !== 5) {
        await route.continue();
        return;
      }
      hold = false;
      const real = await route.fetch();
      await new Promise<void>((resolve) => {
        releaseRead = resolve;
      });
      await route.fulfill({ response: real });
    });

    await button("Mute preview").click();
    await score.focus();
    await page.keyboard.press("Space");
    await page.locator('.playing-measure[data-bar="16"]').waitFor();
    await button("Later bars").evaluate((control) => control.focus({ preventScroll: true }));
    // The duo has no attacks after its opening bar. This skip does not miss any scheduled note.
    await clockAt(window, 97_440);
    await page.getByText("Loading playback page…", { exact: true }).waitFor();
    expect(calls.reads).toEqual([expect.objectContaining({ first: 5, count: 16 })]);
    expect(await page.locator(".score-playhead").count()).toBe(0);
    expect(await window.hasFocus()).toBe(true);

    // A real read is still outstanding. Returning permits an intentional draft on the restored score.
    await button("Return to editing").click();
    await page.keyboard.press("1");
    await expect.poll(() => page.locator(".caret.typing").innerText()).toBe("1");
    expect(await button("Follow playback").getAttribute("aria-pressed")).toBe("false");
    expect(await button("Follow playback").isDisabled()).toBe(true);
    expect(calls.writes).toEqual([]);
    await page.keyboard.press("Escape");
    await button("Follow playback").click();
    await page.getByText("Loading playback page…", { exact: true }).waitFor();
    expect(calls.reads).toHaveLength(1);
    await page.keyboard.press("Space");
    await button("Play MIDI preview").waitFor();
    expect(await window.text()).toBe(caret);
    expect(await scroll()).toEqual(original);
    expect(await window.hasFocus()).toBe(true);

    const other = page.getByRole("region", { name: "Global view" }).getByRole("button", { name: "Select track 2" });
    await other.click();
    await expect.poll(() => other.getAttribute("aria-pressed")).toBe("true");
    await button("Play MIDI preview").click();
    await page.locator('.playing-measure[data-bar="16"]').waitFor();
    await clockAt(window, 97_440);
    await page.getByText("Loading playback page…", { exact: true }).waitFor();
    expect(calls.reads.filter(({ first }) => first === 5)).toHaveLength(1);
    releaseRead();
    await page.locator('.playback-page .playing-measure[data-bar="17"]').waitFor();
    expect(await window.isInSight("score-playhead")).toBe(true);
    const finalReads = calls.reads.filter(({ first }) => first === 5);
    expect(finalReads).toHaveLength(2);
    expect(finalReads[1]?.staff).not.toBe(finalReads[0]?.staff);
    expect(calls.previews()).toBe(2);

    await button("Return to editing").focus();
    await page.keyboard.down("r");
    await clockAt(window, 481_440);
    await button("Play MIDI preview").waitFor();
    expect(await window.hasFocus()).toBe(true);
    expect(await page.locator(".score-playhead").count()).toBe(0);
    expect(await page.locator(".playback-page").isVisible()).toBe(false);
    await page.keyboard.down("r");
    await window.settle();
    expect(calls.writes).toEqual([]);
    await page.keyboard.up("r");
    expect(await button("Undo").isDisabled()).toBe(true);
    expect(await button("Mute preview").getAttribute("aria-pressed")).toBe("true");
    await page.keyboard.press("Space");
    await page.locator('.playing-measure[data-bar="16"]').waitFor();
    const mute = button("Mute preview");
    await mute.focus();
    await page.keyboard.down("r");
    await clockAt(window, 97_440);
    await page.locator('.playback-page .playing-measure[data-bar="17"]').waitFor();
    await clockAt(window, 481_440);
    await button("Play MIDI preview").waitFor();
    expect(await mute.evaluate((node) => document.activeElement === node)).toBe(true);
    await score.focus();
    await page.keyboard.down("r");
    await window.settle();
    expect(calls.writes).toEqual([]);
    await page.keyboard.up("r");

    await page.keyboard.down("ArrowRight");
    await expect.poll(() => window.text()).toMatch(/^Bar 16, beat 2,/);
    await page.keyboard.down("ArrowRight");
    await expect.poll(() => window.text()).toMatch(/^Bar 16, beat 3,/);
    await page.keyboard.up("ArrowRight");
    expect(window.complaints).toEqual([]);
  } finally {
    releaseRead();
    await page.close();
  }
});

test("Follow stays unavailable while a typed fret is waiting for Enter or Escape", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.choose("longGuitar");
    await window.goTo(16);
    await silentClock(window);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const score = page.getByRole("application", { name: "Score" });
    const draft = page.locator(".caret.typing");
    const calls = trackCalls(window);
    await score.focus();
    await page.keyboard.press("Space");
    await page.locator('.playing-measure[data-bar="16"]').waitFor();
    await page.keyboard.press("1");
    await expect.poll(() => draft.innerText()).toBe("1");
    const caret = await window.text();
    const follow = button("Follow playback");
    const point = await follow.boundingBox();
    if (!point) throw new Error("Missing the Follow playback toggle.");
    await page.mouse.click(point.x + point.width / 2, point.y + point.height / 2);
    expect(await follow.getAttribute("aria-pressed")).toBe("false");
    expect(await follow.isDisabled()).toBe(true);
    await advance(window, 0, 97_440);
    await expect.poll(() => page.locator(".playback-bar").innerText()).toBe("Bar 17");
    expect(await page.locator(".playback-page").isVisible()).toBe(false);
    expect(await draft.innerText()).toBe("1");
    expect(await window.text()).toBe(caret);
    expect(await window.caretInSight()).toBe(true);
    expect(await button("Undo").isEnabled()).toBe(true);
    expect(calls.reads).toEqual([]);
    expect(calls.writes).toEqual([]);

    await score.focus();
    await page.keyboard.press("Escape");
    await expect.poll(() => draft.count()).toBe(0);
    expect(await follow.isEnabled()).toBe(true);
    await button("Next bar").click();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 17, beat 1,/);
    expect(calls.reads).toHaveLength(1);
    expect(calls.writes).toEqual([]);
    expect(await button("Undo").isDisabled()).toBe(true);
  } finally {
    await page.close();
  }
});

test("visible context ink works with a hidden caret while a wholly offscreen range cannot be cut", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.choose("longGuitar");
    await window.goTo(16);
    await silentClock(window);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const score = page.getByRole("application", { name: "Score" });
    const context = page.getByRole("menu", { name: "Measure actions" });
    const target = page.locator(".bar-action-target");
    const calls = trackCalls(window);
    const [guide] = await window.boxes("guide");
    const fret = (await window.frets()).find(
      ({ x, y }) => guide && Math.abs(guide.x - x) < 3 && y >= guide.y && y <= guide.y + guide.height,
    );
    if (!guide || !fret) throw new Error("Missing the drawn beat of bar 16.");
    const end = await score.evaluate(({ scrollTop, scrollLeft }) => ({ scrollTop, scrollLeft }));

    await button("Select bar 1").click();
    await window.settle();
    expect(await target.innerText()).toMatch(/Selected bar 1 ·/);
    await score.focus();
    await page.keyboard.press("Space");
    await page.locator('.playing-measure[data-bar="16"]').waitFor();
    expect(await window.caretInSight()).toBe(true);
    expect(await button("Edit").isDisabled()).toBe(true);
    await page.keyboard.press("Control+x");
    await page.keyboard.press("Delete");
    await window.settle();
    expect(calls.writes).toEqual([]);
    expect(await target.innerText()).toMatch(/Selected bar 1 ·/);
    await page.keyboard.press("Space");

    await window.goTo(1);
    await score.focus();
    await page.keyboard.press("Space");
    await page.locator('.playing-measure[data-bar="1"]').waitFor();
    await score.evaluate((sheet, scroll) => sheet.scrollTo(scroll.scrollLeft, scroll.scrollTop), end);
    await expect.poll(() => button("Follow playback").getAttribute("aria-pressed")).toBe("false");
    expect(await window.caretInSight()).toBe(false);
    expect(await button("Edit").isDisabled()).toBe(true);
    await page.keyboard.press("r");
    await page.mouse.click(fret.x, fret.y, { button: "right" });
    await context.waitFor();
    expect(await target.innerText()).toMatch(/Selected bar 16 ·/);
    expect(await window.text()).toMatch(/^Bar 1, beat 1,/);
    expect(calls.writes).toEqual([]);
    await context.getByRole("menuitem", { name: "Copy", exact: true }).click();
    await window.settle();
    expect(calls.writes).toEqual([
      expect.objectContaining({
        action: expect.objectContaining({
          do: "bars",
          command: "copy",
          from: expect.objectContaining({ number: 16 }),
          to: expect.objectContaining({ number: 16 }),
        }),
      }),
    ]);
    expect(await button("Undo").isDisabled()).toBe(true);
    expect(await window.hasFocus()).toBe(true);
    await page.keyboard.press("Space");

    await window.goTo(16);
    await score.focus();
    await page.keyboard.press("Space");
    await page.locator('.playing-measure[data-bar="16"]').waitFor();
    await advance(window, 0, 97_440);
    const passiveFret = await linkedInkInView(window);
    await page.mouse.click(passiveFret.x, passiveFret.y, { button: "right" });
    expect(await context.count()).toBe(0);
    expect(await window.text()).toMatch(/^Bar 16, beat 1,/);
    expect(calls.writes).toHaveLength(1);
    expect(await button("Stop MIDI preview").isEnabled()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("bar navigation reveals a hidden fret before a second action can commit it", async () => {
  const window = await desk.open({ width: 1000, height: 700 });
  const { page } = window;
  try {
    await window.choose("longGuitar");
    await window.goTo(16);
    await silentClock(window);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const score = page.getByRole("application", { name: "Score" });
    const draft = page.locator(".caret.typing");
    const barField = page.getByLabel("Bar", { exact: true });
    const calls = trackCalls(window);
    await score.focus();
    await page.keyboard.press("Space");
    await page.locator('.playing-measure[data-bar="16"]').waitFor();
    await page.keyboard.press("1");
    await expect.poll(() => draft.innerText()).toBe("1");
    const caret = await window.text();
    const hideDraft = async () => {
      await score.evaluate((sheet) => sheet.scrollTo(0, 0));
      await expect.poll(() => window.caretInSight()).toBe(false);
      expect(await button("Stop MIDI preview").isEnabled()).toBe(true);
      expect(await draft.innerText()).toBe("1");
    };
    const unchanged = async () => {
      expect(calls.writes).toEqual([]);
      expect(calls.reads).toEqual([]);
      expect(await window.text()).toBe(caret);
      expect(await draft.innerText()).toBe("1");
      expect(await button("Stop MIDI preview").isEnabled()).toBe(true);
      expect(await barField.inputValue()).toBe("16");
    };
    await hideDraft();
    await window.goTo(17);
    expect(await window.caretInSight(), "Go to bar reveals the draft").toBe(true);
    expect(await window.hasFocus()).toBe(true);
    await unchanged();

    await hideDraft();
    const client = await window.sheetClient();
    const fret = (await window.frets()).find(
      ({ x, y }) => x > client.x && x < client.x + client.width && y > client.y && y < client.y + client.height,
    );
    if (!fret) throw new Error("Missing visible TAB ink on another bar.");
    await page.mouse.click(fret.x, fret.y);
    await window.settle();
    await unchanged();
    expect(await window.caretInSight()).toBe(false);

    await button("Return to editing").click();
    expect(await window.caretInSight()).toBe(true);
    expect(await window.hasFocus()).toBe(true);
    await unchanged();

    await hideDraft();
    await button("Next bar").click();
    await window.settle();
    expect(await window.caretInSight(), "Next bar reveals the draft").toBe(true);
    expect(await window.hasFocus()).toBe(true);
    await unchanged();
    await clockAt(window, 3600);
    expect(await page.locator(".playback-bar").innerText()).toBe("Bar 16");
    await button("Next bar").click();
    await window.settle();
    expect(calls.writes).toHaveLength(1);
    expect(await window.text()).toMatch(/^Bar 17, beat 1,/);
    expect(await button("Undo").isEnabled()).toBe(true);

    await button("Previous bar").click();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 16, beat 1,/);
    expect(calls.writes).toHaveLength(1);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("track activation reveals a hidden draft while Stop and a deliberate switch remain available", async () => {
  const window = await desk.open({ width: 980, height: 620 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await window.goTo(16);
    await silentClock(window);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const score = page.getByRole("application", { name: "Score" });
    const other = page.getByRole("region", { name: "Global view" }).getByRole("button", { name: "Select track 2" });
    const draft = page.locator(".caret.typing");
    const calls = trackCalls(window);
    await score.focus();
    await page.keyboard.press("Space");
    await page.locator('.playing-measure[data-bar="16"]').waitFor();
    await page.keyboard.press("1");
    await expect.poll(() => draft.innerText()).toBe("1");
    const caret = await window.text();
    const hideDraft = async () => {
      await score.evaluate((sheet) => sheet.scrollTo(0, 0));
      await expect.poll(() => window.caretInSight()).toBe(false);
      expect(await button("Stop MIDI preview").isEnabled()).toBe(true);
      expect(await draft.innerText()).toBe("1");
    };
    await hideDraft();

    await other.click();
    await window.settle();
    expect(await window.caretInSight(), "track activation reveals the draft").toBe(true);
    expect(await window.hasFocus()).toBe(true);
    expect(calls.writes).toEqual([]);
    expect(calls.reads).toEqual([]);
    expect(await other.getAttribute("aria-pressed")).toBe("false");
    expect(await draft.innerText()).toBe("1");
    expect(await window.text()).toBe(caret);

    await hideDraft();
    await button("Stop MIDI preview").click();
    await button("Play MIDI preview").waitFor();
    expect(await draft.innerText()).toBe("1");
    await score.focus();
    await page.keyboard.press("Escape");
    await other.click();
    await expect.poll(() => other.getAttribute("aria-pressed")).toBe("true");
    expect(await window.text()).toMatch(/^Bar 16, beat 1,/);
    expect(calls.writes).toEqual([]);
    expect(calls.reads).toHaveLength(1);
    expect(await button("Undo").isDisabled()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
