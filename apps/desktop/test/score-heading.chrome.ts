import { type ComponentProps, createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterAll, beforeAll, expect, test } from "vitest";
import { ScoreHeading } from "../src/editor/ScoreHeading.tsx";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

test("the first system names the active guitar and its open strings before linked notation and TAB", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page, shortcuts } = window;
  try {
    await window.choose("guitarDuo");
    const heading = page.locator(".editable-score .score-heading");
    expect(await heading.count(), "The first editable projection needs a score heading").toBe(1);
    expect(await heading.getByText("Guitar 1", { exact: true }).isVisible()).toBe(true);
    expect(await heading.getByText("♩ = 120", { exact: true }).isVisible()).toBe(true);
    expect(await heading.innerText()).toContain("E4 B3 G3 D3 A2 E2");
    expect(await heading.innerText()).not.toContain("Capo");

    const original = await heading.boundingBox();
    if (!original) throw new Error("Missing heading geometry");

    await page
      .getByRole("complementary", { name: "Inspector" })
      .getByRole("button", { name: "Select track 2" })
      .click();
    await window.settle();
    expect(await heading.getByText("Guitar 2", { exact: true }).isVisible()).toBe(true);
    await window.press(shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    const zoomed = await heading.boundingBox();
    const [head] = await window.heads();
    const [fret] = await window.frets();
    if (!zoomed || !head || !fret) throw new Error("Missing heading or linked note");
    expect(zoomed.height).toBeGreaterThan(original.height);
    const credit = await window.credit();
    if (!credit) throw new Error("Missing renderer attribution");
    expect(zoomed.y + zoomed.height).toBeLessThan(credit.y);
    expect(zoomed.y + zoomed.height).toBeLessThan(head.y);
    expect(head.y).toBeLessThan(fret.y);

    await window.click(head);
    expect(await window.text()).toBe("Bar 1, beat 1, at E5: E5, sounds E4, string 1 fret 0, quarter");
    const selected = await window.marks("selection");
    expect(selected).toHaveLength(2);
    await window.click(fret);
    expect(await window.text()).toBe("Bar 1, beat 1, string 1: E5, sounds E4, string 1 fret 0, quarter");
    expect(await window.marks("selection")).toEqual(selected);

    const caret = await window.text();
    const history = () =>
      Promise.all(["Undo", "Redo"].map((name) => page.getByRole("button", { name, exact: true }).isEnabled()));
    const before = await history();
    const writes: unknown[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const body = request.postDataJSON();
      if (body?.call === "submit") writes.push(body);
    });
    await heading.getByText("Guitar 2", { exact: true }).click();
    await heading.getByText("♩ = 120", { exact: true }).click({ button: "right" });
    await window.settle();
    expect(await window.text()).toBe(caret);
    expect(await window.marks("selection")).toEqual(selected);
    expect(await history()).toEqual(before);
    expect(await page.getByRole("menu").count()).toBe(0);
    expect(writes).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a later editing window begins with its own first visible bar and no score heading", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  try {
    await window.choose("longGuitar");
    await window.goTo(17);
    expect(await window.text()).toMatch(/^Bar 17, /);
    expect(await window.page.getByRole("button", { name: "Earlier bars" }).isVisible()).toBe(true);
    expect(await window.page.locator(".sheet .score-heading").count()).toBe(0);
    expect((await window.frets()).length).toBeGreaterThan(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("the compact heading and first staff fit at 720 × 480 and pan together on fixed paper", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const heading = sheet.locator(".score-heading");
    const drawing = sheet.locator(".drawing");
    const client = await window.sheetClient();
    const [head] = await window.heads();
    if (!head) throw new Error("Missing first note");
    expect(await window.isInSight("score-heading")).toBe(true);
    expect(await window.caretInSight()).toBe(true);
    expect(head.y).toBeGreaterThan(client.y);
    expect(head.y).toBeLessThan(client.y + client.height);

    await page.getByRole("button", { name: "Fixed page width", exact: true }).click();
    await window.settle();
    await sheet.evaluate((score) => score.scrollTo(0, 0));
    const before = await Promise.all([heading.boundingBox(), drawing.boundingBox()]);
    await sheet.evaluate((score) => score.scrollTo(128, 24));
    const after = await Promise.all([heading.boundingBox(), drawing.boundingBox()]);
    for (const [index, original] of before.entries()) {
      if (!original) throw new Error("Missing heading or drawing geometry");
      expect(after[index]).toMatchObject({ x: original.x - 128, y: original.y - 24, width: original.width });
    }
    await sheet.evaluate((score) => score.scrollTo(0, 0));
    await window.click((await window.frets())[0]);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, string 1: E5,/);
    expect(await window.caretInSight()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test.each(["Return to editing", "Stop MIDI preview"])(
  "the first playback projection has just one heading before %s restores the edit page",
  async (exit) => {
    const window = await desk.open({ width: 1280, height: 800 });
    const { page } = window;
    try {
      await window.choose("guitarDuo");
      const button = (name: string) => page.getByRole("button", { name, exact: true });
      const overview = page.getByRole("region", { name: "Global view" });
      await overview.getByRole("button", { name: "Select track 2", exact: true }).click();
      await window.settle();
      await button("Select bar 1 on all tracks").click();
      await window.settle();
      const sheet = page.getByRole("application", { name: "Score", exact: true });
      const range = page.getByRole("status", { name: "Bar action scope", exact: true });
      expect(await range.innerText()).toBe("Bar actions · Selected bar 1 · All tracks");
      await sheet.focus();
      await window.press(window.shortcuts.extendToEnd);
      const selectedBars = "Bar actions · Selected bars 1–20 · All tracks";
      expect(await range.innerText()).toBe(selectedBars);
      const caret = await window.text();
      expect(caret).toMatch(/^Bar 20, /);
      const heading = sheet.locator(".score-heading");
      expect(await heading.count()).toBe(0);
      await button("Loop bars").click();

      // Exercise the real preview planner with a frozen, device-free output.
      await page.evaluate(() => {
        class OfflinePreview extends OfflineAudioContext {
          private phase: AudioContextState = "suspended";
          constructor() {
            super(1, 48_000, 48_000);
          }
          override get state() {
            return this.phase;
          }
          override async resume() {
            this.phase = "running";
          }
          async close() {
            this.phase = "closed";
          }
        }
        Object.defineProperty(globalThis, "AudioContext", { value: OfflinePreview });
      });

      await button("Play MIDI preview").click();
      const measure = page.locator('.playback-page .playing-measure[data-bar="1"]');
      await measure.waitFor();
      expect(await heading.count()).toBe(1);
      expect(await heading.getByText("Guitar 2", { exact: true }).isVisible()).toBe(true);
      const front = await heading.boundingBox();
      const mark = await measure.boundingBox();
      if (!front || !mark) throw new Error("Missing playback heading or bar highlight");
      expect(front.y + front.height).toBeLessThan(mark.y);

      await heading.getByText("Guitar 2", { exact: true }).click({ button: "right" });
      expect(await button("Return to editing").isVisible()).toBe(true);
      expect(await page.getByRole("menu").count()).toBe(0);
      expect(await window.text()).toBe(caret);
      expect(await range.innerText()).toBe(selectedBars);
      await button(exit).click();
      await window.settle();
      expect(await window.text()).toBe(caret);
      expect(await range.innerText()).toBe(selectedBars);
      expect(await window.caretInSight()).toBe(true);
      expect(await heading.count()).toBe(0);
      expect(await page.locator(".playback-page").isVisible()).toBe(false);
      if (exit === "Return to editing") await button("Stop MIDI preview").click();
      expect(window.complaints).toEqual([]);
    } finally {
      await page.close();
    }
  },
);

test("long literal credits wrap within the paper, and absent facts consume no rows", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  try {
    const title = [...`\uFEFF<>&'"  ${"界🪕".repeat(80)}`].slice(0, 160).join("");
    const artist = "Ж".repeat(160);
    const author = "م".repeat(160);
    const renderHeading = (props: ComponentProps<typeof ScoreHeading>) =>
      renderToStaticMarkup(createElement(ScoreHeading, props));
    const markup = renderHeading({
      track: "Fretted instrument",
      instrument: {
        kind: "fretted",
        strings: [
          { string: 1, open: { step: "F", alteration: 1, octave: 4 }, midi: 66 },
          { string: 2, open: { step: "B", alteration: -1, octave: 3 }, midi: 58 },
        ],
        capo: 2,
        highestFret: 24,
      },
      tempo: "241/2",
      scale: 2,
      metadata: { title, artist, author },
    });

    await page.evaluate((html) => {
      const fixture = document.createElement("div");
      fixture.id = "heading-fixture";
      Object.assign(fixture.style, { position: "fixed", inset: "0 auto auto 0", width: "100%" });
      fixture.innerHTML = html;
      document.body.append(fixture);
    }, markup);
    const fixture = page.locator("#heading-fixture");
    const titleLine = fixture.locator("h1");
    expect(await titleLine.textContent()).toBe(title);
    expect(await fixture.locator(".score-heading-artist").textContent()).toBe(artist);
    expect(await fixture.locator(".score-heading-author").textContent()).toBe(`Music by ${author}`);
    expect(await fixture.getByText("Tuning F♯4 B♭3", { exact: true }).count()).toBe(1);
    expect(await fixture.getByText("Capo 2", { exact: true }).count()).toBe(1);
    expect(await fixture.getByText("♩ = 241/2", { exact: true }).count()).toBe(1);

    for (const width of [720, 1668]) {
      await page.setViewportSize({ width, height: 800 });
      expect(
        await fixture.evaluate((paper) => {
          const heading = paper.firstElementChild;
          if (!heading) throw new Error("Missing fixture heading");
          const bounds = heading.getBoundingClientRect();
          let previousBottom = bounds.top;
          const range = document.createRange();
          return [...heading.querySelectorAll("h1, p, .score-heading-facts")].map((line) => {
            range.selectNodeContents(line);
            const ink = Array.from(range.getClientRects());
            const fits = ink.every((rect) => rect.left >= bounds.left - 1 && rect.right <= bounds.right + 1);
            const ordered = ink.every((rect) => rect.top >= previousBottom - 1);
            previousBottom = Math.max(...ink.map(({ bottom }) => bottom));
            return { fits, ordered, alignment: getComputedStyle(line).textAlign };
          });
        }),
      ).toEqual([
        { fits: true, ordered: true, alignment: "center" },
        { fits: true, ordered: true, alignment: "center" },
        { fits: true, ordered: true, alignment: "right" },
        { fits: true, ordered: true, alignment: "start" },
        { fits: true, ordered: true, alignment: "start" },
      ]);
    }

    for (const tempo of [null, undefined]) {
      const plain = renderHeading({
        track: "Piano",
        instrument: { kind: "pitched" },
        tempo,
        scale: 1,
        metadata: { title: "", artist: "", author: "" },
      });
      await fixture.evaluate((paper, html) => {
        paper.innerHTML = html;
      }, plain);
      expect(await fixture.locator(".score-heading-credits").count()).toBe(0);
      expect(await fixture.locator(".score-heading-facts").textContent()).toBe(tempo === null ? "Variable tempo" : "");
      expect(await fixture.getByText("Piano", { exact: true }).count()).toBe(1);
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
