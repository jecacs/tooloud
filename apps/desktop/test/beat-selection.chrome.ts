import { fileURLToPath } from "node:url";
import type { Request } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import { Desk, type Point, type Window } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(async () => {
  await desk?.end();
});

const scope = ({ page }: Window) => page.getByRole("status", { name: "Beat selection scope", exact: true });
const selectForward = "Shift+ArrowRight";
const selectBack = "Shift+ArrowLeft";

async function fret(window: Window, text: string) {
  const match = (await window.frets()).find((number) => number.text === text);
  if (!match) throw new Error(`Missing fret ${text}.`);
  return match;
}

async function observeSelection(window: Window) {
  const { page } = window;
  const overlay = page.locator(".beat-selection");
  await expect.poll(() => overlay.count()).toBe(2);
  expect(
    await overlay.evaluateAll((marks) =>
      marks.map((mark) => ({
        view: (mark as HTMLElement).dataset.view,
        background: getComputedStyle(mark).backgroundColor,
        pointer: getComputedStyle(mark).pointerEvents,
        size: mark.getBoundingClientRect().width > 0 && mark.getBoundingClientRect().height > 0,
      })),
    ),
  ).toEqual([
    { view: "staff", background: "rgba(23, 101, 177, 0.2)", pointer: "none", size: true },
    { view: "tab", background: "rgba(23, 101, 177, 0.2)", pointer: "none", size: true },
  ]);
  const tab = await page.locator('.beat-selection[data-view="tab"]').boundingBox();
  const staff = await page.locator('.beat-selection[data-view="staff"]').boundingBox();
  if (!tab || !staff) throw new Error("Missing linked selection ink.");
  const inside = (x: number, box: { x: number; width: number }) => x > box.x && x < box.x + box.width;
  for (const mark of [await fret(window, "3"), await fret(window, "4"), await fret(window, "5")]) {
    expect(inside(mark.x, tab)).toBe(true);
    expect(inside(mark.x, staff)).toBe(true);
  }
  const attacks = (await window.frets()).filter(({ text }) => text === "0" || text === "6");
  expect(attacks.length).toBeGreaterThanOrEqual(3);
  const chordX = (await fret(window, "3")).x;
  for (const { x } of attacks) {
    // At 1.2 the open string and the third fret belong to the same event.
    expect(inside(x, tab)).toBe(Math.abs(x - chordX) < 3);
    expect(inside(x, staff)).toBe(Math.abs(x - chordX) < 3);
  }
  expect(await page.locator(".measure-selection, .whole-score-selection, [data-range='true']").count()).toBe(0);
}

async function drag(window: Window, from: Point, to: Point) {
  const { mouse } = window.page;
  await mouse.move(from.x, from.y);
  await mouse.down();
  await mouse.move(to.x, to.y, { steps: 6 });
  await mouse.up();
  await window.settle();
}

test("draws the two-guitar passage on staff and TAB and keeps unsupported actions blocked", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page, shortcuts } = window;
  await window.choose("guitarDuo");
  await page.locator(".inspector").getByRole("button", { name: "Select track 2", exact: true }).click();
  await window.settle();
  await window.press(
    "ArrowRight",
    "ArrowDown",
    "3",
    "Enter",
    "ArrowRight",
    "4",
    "Enter",
    "ArrowRight",
    "5",
    "Enter",
    "ArrowRight",
    "6",
    "Enter",
  );
  await window.click(await fret(window, "3"));
  await window.change(shortcuts.copyBars);
  const anchor = await window.text();
  expect(anchor).toMatch(/^Bar 1, beat 2, string 2:/);

  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Loop bar").click();
  await page.getByRole("application", { name: "Score" }).focus();
  const musicalCalls: object[] = [];
  const monitor = (request: Request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const body = request.postDataJSON();
    if (body?.call === "submit" || body?.call === "preview") musicalCalls.push(body);
  };
  page.on("request", monitor);
  await window.press(selectForward, selectForward);
  expect(await scope(window).innerText()).toContain("Selected beats 1.2–1.4 · Guitar 2 · Voice 1");
  expect(await window.text()).toBe(anchor);
  await observeSelection(window);
  for (const name of ["Bar", "Play MIDI preview", "Loop bar", "Tie"]) {
    expect(await button(name).isDisabled()).toBe(true);
  }
  expect(await button("Loop bar").getAttribute("aria-pressed")).toBe("true");
  expect(await button("Let ring").isEnabled()).toBe(true);
  await button("Edit").click();
  const edit = page.getByRole("menu", { name: "Edit", exact: true });
  for (const name of ["Cut", "Copy", "Clear contents"]) {
    expect(await edit.getByRole("menuitem", { name, exact: true }).isEnabled()).toBe(true);
  }
  expect(await edit.getByRole("menuitem", { name: "Paste", exact: true }).isDisabled()).toBe(true);
  await window.press("Escape");
  await page.getByRole("application", { name: "Score" }).focus();
  await window.press(
    shortcuts.cutBars,
    shortcuts.copyBars,
    shortcuts.pasteBars,
    shortcuts.pasteBefore,
    shortcuts.duplicateBars,
    "t",
    "1",
    "Space",
    "Shift+F10",
  );
  const neighboring = await fret(window, "6");
  await page.mouse.click(neighboring.x, neighboring.y, { button: "right" });
  expect(await page.getByRole("menu").count()).toBe(0);
  expect(await window.text()).toBe(anchor);
  expect(musicalCalls).toEqual([]);

  await page.setViewportSize({ width: 720, height: 480 });
  await window.settle();
  await window.press(shortcuts.zoomIn);
  expect(await scope(window).innerText()).toContain("Selected beats 1.2–1.4 · Guitar 2 · Voice 1");
  expect(await page.evaluate(() => document.body.scrollWidth)).toBe(720);
  expect(await window.isInSight("beat-selection-focus")).toBe(true);
  await page.setViewportSize({ width: 1280, height: 800 });
  await window.press(shortcuts.resetZoom, "Escape");
  expect(await window.text()).toBe(anchor);
  expect(await page.locator(".beat-selection").count()).toBe(0);

  const end = await window.headOf("5");
  await window.click(end);
  expect(await window.text()).toMatch(/^Bar 1, beat 4,/);
  await window.press(selectBack, selectBack);
  expect(await scope(window).innerText()).toContain("Selected beats 1.2–1.4");
  await observeSelection(window);
  await window.press(selectForward, selectForward);
  expect(await scope(window).innerText()).toContain("Selected beat 1.4");
  await window.press("Escape");

  await drag(window, await fret(window, "5"), await fret(window, "3"));
  expect(await scope(window).innerText()).toContain("Selected beats 1.2–1.4");
  expect(await window.text()).toMatch(/^Bar 1, beat 4, string 2:/);
  await observeSelection(window);
  await window.click(await fret(window, "3"));
  expect(await window.text()).toBe(anchor);
  expect(await scope(window).count()).toBe(0);

  await button("Select bar 1 on all tracks").focus();
  await window.press(selectForward);
  const barScope = page.getByRole("status", { name: "Bar action scope", exact: true });
  expect(await barScope.innerText()).toContain("Selected bars 1–2 · All tracks");
  expect(await page.locator(".measure-selection").count()).toBe(2);
  expect(musicalCalls).toEqual([]);
  expect(window.complaints).toEqual([]);
  page.off("request", monitor);
});

test("links the first written attack and rest of an imported score", async () => {
  const window = await desk.open();
  const { page } = window;
  const guitar = fileURLToPath(new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url));
  const [chooser] = await Promise.all([
    page.waitForEvent("filechooser"),
    page.getByRole("button", { name: "Import score…", exact: true }).click(),
  ]);
  await chooser.setFiles(guitar);
  await page.getByRole("button", { name: "Open imported score", exact: true }).click();
  await window.settle();
  await page.getByRole("application", { name: "Score" }).focus();
  const anchor = await window.text();
  await window.press(selectForward);
  expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.2");
  expect(await page.locator(".beat-selection").count()).toBe(2);
  expect(await window.text()).toBe(anchor);
  await window.press("Escape", "ArrowRight");
  expect(await window.text()).toMatch(/^Bar 1, beat 2,.*rest/i);
  expect(window.complaints).toEqual([]);
});

async function threeWrittenBeats() {
  const window = await desk.open();
  await window.press("3", "Enter", "ArrowRight", "4", "Enter", "ArrowRight", "5", "Enter");
  await window.click(await fret(window, "3"));
  return window;
}

test("Escape retires a held beat drag before release", async () => {
  const window = await threeWrittenBeats();
  const { mouse } = window.page;
  await window.press(selectForward);
  const anchor = await window.text();
  expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.2");
  const from = await fret(window, "4");
  const to = await fret(window, "5");
  await mouse.move(from.x, from.y);
  await mouse.down();
  await mouse.move(to.x, to.y, { steps: 6 });
  await window.press("Escape");
  expect(await scope(window).count()).toBe(0);
  await mouse.up();
  await window.settle();
  expect(await scope(window).count()).toBe(0);
  expect(await window.text()).toBe(anchor);
  expect(window.complaints).toEqual([]);
});

test("a held tone click cannot commit a newer fret draft or move its caret", async () => {
  const window = await threeWrittenBeats();
  const { page } = window;
  const { mouse } = page;
  const submits: object[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const body = request.postDataJSON();
    if (body?.call === "submit") submits.push(body);
  });
  const neighbor = await fret(window, "4");
  await mouse.move(neighbor.x, neighbor.y);
  await mouse.down();
  await window.press("2");
  const draft = await window.text();
  expect(draft).toMatch(/^Bar 1, beat 1,/);
  expect(await page.locator(".caret.typing").innerText()).toBe("2");
  await mouse.up();
  await window.settle();
  expect(submits).toEqual([]);
  expect(await window.text()).toBe(draft);
  expect(await page.locator(".caret.typing").innerText()).toBe("2");
  const command = window.shortcuts.undo.split("+")[0];
  await window.press(`${command}+c`, `${command}+x`);
  expect(submits).toEqual([]);
  expect(await window.text()).toBe(draft);
  expect(await page.locator(".caret.typing").innerText()).toBe("2");
  expect(window.complaints).toEqual([]);
});

test("a moved drag is retired on pointer cancellation or a tab change", async () => {
  const window = await threeWrittenBeats();
  const { page } = window;
  const { mouse } = page;
  const sheet = page.getByRole("application", { name: "Score" });
  try {
    await window.press(selectForward);
    const begin = async () => {
      const from = await fret(window, "4");
      const to = await fret(window, "5");
      await mouse.move(from.x, from.y);
      await mouse.down();
      await mouse.move(to.x, to.y, { steps: 6 });
    };
    await sheet.evaluate((element) => {
      element.addEventListener("pointerdown", (event) => {
        element.setAttribute("data-test-pointer", String((event as PointerEvent).pointerId));
      });
    });
    await begin();
    await sheet.evaluate((element) => {
      const pointerId = Number(element.getAttribute("data-test-pointer"));
      element.dispatchEvent(new PointerEvent("pointercancel", { pointerId, bubbles: true }));
    });
    await mouse.up();
    await window.settle();
    expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.2");

    await begin();
    // Programmatic activation changes the document while Chrome still holds the button down.
    await page.getByRole("button", { name: "New score", exact: true }).evaluate((element) => {
      (element as HTMLButtonElement).click();
    });
    await window.settle();
    await mouse.up();
    await sheet.focus();
    await window.change("7");
    expect((await window.frets()).map(({ text }) => text)).toEqual(["7"]);
    await page.getByRole("tablist", { name: "Open scores" }).getByRole("tab").first().click();
    await window.settle();
    await sheet.focus();
    expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.2");
    await window.change("Backspace");
    expect((await window.frets()).map(({ text }) => text)).toEqual(["5"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("same-page extension reveals the endpoint after manual scrolling pauses Follow", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page, shortcuts } = window;
  try {
    const sheet = page.getByRole("application", { name: "Score" });
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const scroll = () => sheet.evaluate(({ scrollLeft, scrollTop }) => [scrollLeft, scrollTop]);
    await window.press(
      "3",
      "Enter",
      "ArrowRight",
      "4",
      "Enter",
      "ArrowRight",
      "5",
      "Enter",
      "ArrowRight",
      "6",
      "Enter",
    );
    await button("Fixed page width").click();
    await sheet.focus();
    await window.press(shortcuts.zoomIn, shortcuts.zoomIn, shortcuts.zoomIn);
    await page.evaluate(() => {
      class SilentOutput {
        readonly sampleRate = 48_000;
        readonly destination = {};
        readonly currentTime = 0;
        state = "suspended";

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
            connect() {},
            disconnect() {},
            gain: {
              value: 0,
              cancelScheduledValues() {},
              setValueAtTime() {},
              linearRampToValueAtTime() {},
              exponentialRampToValueAtTime() {},
            },
          };
        }
        createOscillator() {
          return { frequency: { value: 0 }, connect() {}, disconnect() {}, start() {}, stop() {} };
        }
      }
      Object.defineProperty(globalThis, "AudioContext", { value: SilentOutput });
    });

    await button("Play MIDI preview").click();
    await expect
      .poll(async () => ({
        phase: await page.locator(".preview-scope").getAttribute("data-phase"),
        message: await page.locator(".song-feedback").allTextContents(),
      }))
      .toEqual({ phase: "playing", message: [] });
    await sheet.focus();
    expect(await button("Follow playback").getAttribute("aria-pressed")).toBe("true");
    const anchor = await window.text();
    expect(anchor).toMatch(/^Bar 1, beat 4,/);
    const from = await fret(window, "6");
    const neighbor = await fret(window, "5");
    const viewport = await window.sheetClient();
    const delta = Math.round((from.x + neighbor.x) / 2 - viewport.x);
    expect(delta).not.toBe(0);
    await sheet.evaluate((element, distance) => {
      element.scrollLeft += distance;
    }, delta);
    await expect.poll(() => button("Follow playback").getAttribute("aria-pressed")).toBe("false");
    expect(await window.caretInSight()).toBe(true);
    expect((await fret(window, "5")).x).toBeLessThan((await window.sheetClient()).x);
    const manual = await scroll();
    await window.press(selectForward);
    expect(await scroll()).toEqual(manual);

    await window.press(selectBack);
    expect(await scope(window).innerText()).toContain("Selected beats 1.3–1.4");
    expect(await window.text()).toBe(anchor);
    expect(await window.isInSight("beat-selection-focus")).toBe(true);
    expect(await scroll()).not.toEqual(manual);

    // The selection end can be far from the original tone on a zoomed sheet.
    await sheet.evaluate((element) => {
      element.scrollLeft = element.scrollWidth;
    });
    await expect.poll(() => window.caretInSight()).toBe(false);
    await window.press(selectBack);
    expect(await scope(window).innerText()).toContain("Selected beats 1.2–1.4");
    expect(await window.text()).toBe(anchor);
    expect(await window.isInSight("beat-selection-focus")).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("returning focus to the sheet does not restore a held tone click", async () => {
  const window = await threeWrittenBeats();
  const { page } = window;
  const { mouse } = page;
  const sheet = page.getByRole("application", { name: "Score" });
  const anchor = await window.text();
  const neighbor = await fret(window, "4");
  await mouse.move(neighbor.x, neighbor.y);
  await mouse.down();
  await sheet.evaluate((element) => {
    (element as HTMLElement).blur();
  });
  expect(await window.hasFocus()).toBe(false);
  await sheet.focus();
  expect(await window.hasFocus()).toBe(true);
  await mouse.up();
  await window.settle();
  expect(await window.text()).toBe(anchor);
  expect(window.complaints).toEqual([]);
});
