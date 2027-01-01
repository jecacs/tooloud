import { afterAll, beforeAll, expect, test } from "vitest";
import type { Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(async () => desk?.end());

const button = (window: Window, name: string) => window.page.getByRole("button", { name, exact: true });

async function submit(window: Window, use: () => Promise<unknown>): Promise<Submitted> {
  const [response] = await Promise.all([
    window.page.waitForResponse(
      (res) => new URL(res.url()).pathname === "/session" && res.request().postDataJSON()?.call === "submit",
    ),
    use(),
  ]);
  await window.settle();
  const { ok } = (await response.json()) as { ok?: Submitted };
  if (!ok) throw new Error("Missing session reply.");
  expect(ok.reply.result).toBe("done");
  return ok;
}

test("a new opening bar carries each piano hand's clef and key", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    await window.choose("piano");
    await button(window, "Bar").click();
    const inserted = await submit(window, () =>
      window.page.getByRole("menuitem", { name: "Insert bar before", exact: true }).click(),
    );
    expect(inserted.page.score.parts[0]?.staves.map(({ bars }) => [bars[0]?.clef, bars[0]?.writtenKey])).toEqual([
      ["treble", 2],
      ["bass", 2],
    ]);
    const first = inserted.page.score.measures[0]?.measure;
    const former = inserted.page.score.measures[1]?.measure;
    expect(first).not.toBe(former);
    const undone = await submit(window, () => button(window, "Undo").click());
    expect(undone.page.score.measures[0]?.measure).toBe(former);
    const redone = await submit(window, () => button(window, "Redo").click());
    expect(redone.page.score.measures[0]?.measure).toBe(first);
  } finally {
    await window.page.close();
  }
});

test("the palette explains a cross-string candidate and its accepted tie", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    await window.change("0");
    await window.press("ArrowRight", "ArrowDown");
    await window.change("5", "Enter");
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    const warning = window.page.getByText(/The tie to the next note changes spelling or fingering/);
    await expect.poll(() => warning.isVisible()).toBe(true);
    const tied = await submit(window, () => button(window, "Tie").click());
    const first = tied.page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
    expect(first?.kind === "notes" && first.notes[0]?.tieMusicXmlOutgoingLimited).toBe(true);
    expect(await warning.isVisible()).toBe(true);

    await window.click((await window.frets()).find(({ text }) => text === "5"));
    const incoming = window.page.getByText(/The tie from the previous note changes spelling or fingering/);
    await expect.poll(() => incoming.isVisible()).toBe(true);
  } finally {
    await window.page.close();
  }
});

test("the Undo limit notice is visible only after earlier edits expire", { timeout: 90000 }, async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    const notice = window.page.getByText("Older edits reached the 64-edit Undo limit.", { exact: true });
    let last = await window.change("0", "Enter");
    for (let edit = 2; edit <= 64; edit += 1) {
      const expected = String(BigInt(last.page.score.revision) + 1n);
      last = await window.change(edit % 2 === 0 ? "2" : "0", "Enter");
      expect(last.reply).toMatchObject({ result: "done", revision: expected, change: { kind: "edited" } });
    }
    expect(await notice.count()).toBe(0);
    const advanced = await window.change("0", "Enter");
    expect(advanced.page.undoHistoryTruncated).toBe(true);
    await expect.poll(() => notice.isVisible()).toBe(true);
    const undone = await submit(window, () => button(window, "Undo").click());
    expect(undone.page.canRedo).toBe(true);
    expect(await notice.isVisible()).toBe(true);
    await window.choose("piano");
    expect(await notice.count()).toBe(0);
  } finally {
    await window.page.close();
  }
});

test("off-page Undo and Redo follow a tie in the mounted score", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.goTo(8);
    await button(window, "Bar").click();
    await page.getByRole("menuitem", { name: "Insert bars…", exact: true }).click();
    await page.getByLabel("Placement").selectOption("insertAfter");
    await page.getByLabel("Number of bars").fill("20");
    const extended = await submit(window, () => button(window, "Apply").click());
    expect(extended.page.score.measureCount).toBe(28);

    await window.goTo(1);
    await window.change("0");
    await window.press("ArrowRight");
    await window.change("0");
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    await submit(window, () => button(window, "Tie").click());

    const arcs = page.locator(".drawing svg path[data-tie]:visible");
    for (const [action, expected] of [
      ["Undo", 0],
      ["Redo", 2],
    ] as const) {
      await window.goTo(25);
      expect(await window.text()).toContain("Bar 25");
      const followed = await submit(window, () => button(window, action).click());
      expect(followed.page.stops[followed.page.caret]?.number).toBe(1);
      expect(await window.text()).toContain("Bar 1,");
      await expect.poll(() => arcs.count()).toBe(expected);
    }
  } finally {
    await page.close();
  }
});

test("the preview schedules two plucks when an equal pitch rings on another string", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.change("0");
    await window.press("ArrowRight", "ArrowDown");
    await window.change("5", "Enter");
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    await submit(window, () => button(window, "Let ring").click());

    await page.evaluate(() => {
      const probe = { time: 0, attacks: [] as number[][] };
      Object.assign(globalThis, { ringProbe: probe });
      class OfflinePreview extends OfflineAudioContext {
        constructor() {
          super(1, 96000, 48000);
        }
        private phase: AudioContextState = "suspended";
        override get state() {
          return this.phase;
        }
        override get currentTime() {
          return probe.time;
        }
        override async resume() {
          this.phase = "running";
        }
        async close() {
          this.phase = "closed";
        }
        override createOscillator() {
          const oscillator = super.createOscillator();
          const start = oscillator.start.bind(oscillator);
          oscillator.start = (when = 0) => {
            probe.attacks.push([oscillator.frequency.value, when]);
            start(when);
          };
          return oscillator;
        }
      }
      Object.defineProperty(globalThis, "AudioContext", { value: OfflinePreview });
    });

    await button(window, "Play MIDI preview").click();
    const attacks = (time?: number) =>
      page.evaluate((clock) => {
        const { ringProbe } = globalThis as typeof globalThis & {
          ringProbe: { time: number; attacks: number[][] };
        };
        if (clock !== undefined) ringProbe.time = clock;
        return ringProbe.attacks;
      }, time);
    await expect.poll(async () => (await attacks()).length).toBeGreaterThanOrEqual(1);
    await attacks(0.45);
    await expect.poll(async () => (await attacks()).length).toBe(2);
    const [first, second] = await attacks();
    expect(first?.[0]).toBeCloseTo(329.6276);
    expect(second?.[0]).toBeCloseTo(329.6276);
    expect((second?.[1] ?? 0) - (first?.[1] ?? 0)).toBeCloseTo(0.5);
    await button(window, "Stop MIDI preview").click();
  } finally {
    await page.close();
  }
});
