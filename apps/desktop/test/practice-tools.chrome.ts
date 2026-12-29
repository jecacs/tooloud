import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Locator, Page } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview, PreviewCall } from "../src/playback/player.ts";
import type { ImportAccepted } from "../src/session/protocol.ts";
import { Desk } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-practice-tools-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  desk = await Desk.start();
});
afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (priorLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = priorLibrary;
    if (library) await rm(library, { recursive: true, force: true });
  }
});

test("the open score has independent, off-by-default practice controls", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    const display = page.getByRole("group", { name: "Preview display" });
    const count = display.getByRole("button", { name: "Count-in", exact: true });
    const metronome = display.getByRole("button", { name: "Metronome", exact: true });
    expect(await count.count()).toBe(1);
    expect(await metronome.count()).toBe(1);
    expect(await count.getAttribute("aria-pressed")).toBe("false");
    expect(await metronome.getAttribute("aria-pressed")).toBe("false");
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const draft = page.locator(".caret.typing");
    await sheet.focus();
    await page.keyboard.press("2");
    await expect.poll(() => draft.innerText()).toBe("2");
    const caret = await window.text();
    await count.click();
    expect(await draft.innerText()).toBe("2");
    expect(await window.text()).toBe(caret);
    expect(await count.getAttribute("aria-pressed")).toBe("true");
    expect(await metronome.getAttribute("aria-pressed")).toBe("false");
    await metronome.click();
    await count.click();
    expect(await count.getAttribute("aria-pressed")).toBe("false");
    expect(await metronome.getAttribute("aria-pressed")).toBe("true");
    const edited = await window.change("Enter");
    expect(edited.reply.result).toBe("done");
    expect(await count.getAttribute("aria-pressed")).toBe("false");
    expect(await metronome.getAttribute("aria-pressed")).toBe("true");
  } finally {
    await page.close();
  }
});

interface Attack {
  readonly kind: "guitar" | "click";
  readonly frame: number;
  readonly amplitude: number;
}

declare global {
  interface Window {
    practiceToolsClock: {
      move(frame: number): number;
      reads(): number;
      runs(): { starts: Attack[]; closed: boolean }[];
    };
  }
}

/** Instrument the application's Player without a device and without substituting the host's score. */
async function silentClock(page: Page, rate: number) {
  await page.evaluate((sampleRate) => {
    const runs: Output[] = [];
    let reads = 0;
    const noop = () => {};
    const node = () => ({ connect: noop, disconnect: noop });
    class Output {
      readonly sampleRate = sampleRate;
      readonly destination = {};
      readonly starts: Attack[] = [];
      frame = 0;
      state: AudioContextState = "suspended";
      onstatechange: (() => void) | null = null;

      constructor() {
        runs.push(this);
      }

      get currentTime() {
        reads += 1;
        return this.frame / sampleRate;
      }

      async resume() {
        this.state = "running";
      }

      async close() {
        this.state = "closed";
      }

      createChannelMerger() {
        return node();
      }

      createGain() {
        return {
          ...node(),
          gain: {
            value: 0,
            cancelScheduledValues: noop,
            setValueAtTime: noop,
            linearRampToValueAtTime: noop,
            exponentialRampToValueAtTime: noop,
          },
        };
      }

      createBuffer(_channels: number, length: number) {
        const samples = new Float32Array(length);
        return { length, getChannelData: () => samples };
      }

      createBufferSource() {
        const source = {
          ...node(),
          buffer: null as ReturnType<Output["createBuffer"]> | null,
          start: (seconds: number) => {
            const amplitude = Math.max(...(source.buffer?.getChannelData() ?? []));
            this.starts.push({ kind: "click", frame: Math.round(seconds * sampleRate), amplitude });
          },
          stop: noop,
        };
        return source;
      }

      createOscillator() {
        return {
          ...node(),
          frequency: { value: 0 },
          start: (seconds: number) =>
            this.starts.push({ kind: "guitar", frame: Math.round(seconds * sampleRate), amplitude: 0 }),
          stop: noop,
        };
      }
    }
    Object.defineProperty(globalThis, "AudioContext", { configurable: true, value: Output });
    window.practiceToolsClock = {
      move(frame) {
        const run = runs.at(-1);
        if (!run) throw new Error("Missing practice output.");
        run.frame = frame;
        return reads;
      },
      reads: () => reads,
      runs: () => runs.map(({ starts, state }) => ({ starts, closed: state === "closed" })),
    };
  }, rate);
  return {
    async tick(frame: number) {
      const reads = await page.evaluate((at) => window.practiceToolsClock.move(at), frame);
      await page.waitForFunction((previous) => window.practiceToolsClock.reads() > previous, reads);
    },
    runs: () => page.evaluate(() => window.practiceToolsClock.runs()),
  };
}

function controls(page: Page) {
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const display = page.getByRole("group", { name: "Preview display" });
  return {
    display,
    count: button("Count-in"),
    metronome: button("Metronome"),
    disclosure: button("Practice tools"),
    stop: button("Stop MIDI preview"),
    play: button("Play MIDI preview"),
    loop: button("Loop bar"),
    follow: button("Follow playback"),
    speed: page.getByRole("combobox", { name: "Preview speed" }),
    position: display.locator(".playback-bar"),
    sheet: page.getByRole("application", { name: "Score", exact: true }),
  };
}

function requests(page: Page) {
  const previews: PreviewCall[] = [];
  const reads: { first: number }[] = [];
  const writes: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const call = request.postDataJSON();
    if (call.call === "preview") previews.push(call);
    if (call.call === "read") reads.push(call.page);
    if (call.call === "submit" || call.call === "project") writes.push(call.call);
  });
  return { previews, reads, writes };
}

const frames = [
  { rate: 44_100, lead: 1_323, width: 720, height: 480, scale: 1 },
  { rate: 48_000, lead: 1_440, width: 1668, height: 1014, scale: 2 },
] as const;

test.each(frames)(
  "a one-bar count precedes the two guitars and one downbeat at $rate Hz and $width px",
  async ({ rate, lead, ...viewport }) => {
    const window = await desk.open(viewport);
    const { page } = window;
    try {
      await window.choose("guitarDuo");
      const clock = await silentClock(page, rate);
      const c = controls(page);
      const calls = requests(page);
      const caret = await window.text();
      const headerHeight = () => page.locator("header.bar").evaluate((node) => node.getBoundingClientRect().height);
      const stoppedHeight = await headerHeight();
      const captures = process.env.TOO_LOUD_PRACTICE_CAPTURES;
      const capture = async (label: string) => {
        if (captures) await page.screenshot({ path: join(captures, `practice-${viewport.width}-${label}.png`) });
      };

      expect(await c.display.locator(".preview-tempo").getAttribute("title")).toBe("♩ = 120");
      if (viewport.width === 720) await c.disclosure.click();
      await c.count.click();
      await c.metronome.click();
      expect(await c.count.getAttribute("aria-pressed")).toBe("true");
      expect(await c.metronome.getAttribute("aria-pressed")).toBe("true");
      await capture("toggles");
      if (viewport.width === 720) await page.keyboard.press("Escape");
      await c.loop.click();
      await c.speed.selectOption("50");
      await c.sheet.focus();
      await page.keyboard.press("Space");
      await expect.poll(() => c.position.innerText()).toBe("Count-in…");
      await clock.tick(lead);
      await expect.poll(() => c.position.innerText()).toBe("Count 1 / 4");
      await page.keyboard.press("Space");
      await expect.poll(() => c.play.isVisible()).toBe(true);
      expect((await clock.runs())[0]).toMatchObject({
        starts: [expect.objectContaining({ kind: "click", frame: lead })],
        closed: true,
      });
      expect(await c.position.innerText()).toBe("Bar 1 · Beat 1");
      expect(await window.text()).toBe(caret);

      await page.keyboard.press("Space");
      await expect.poll(() => c.position.innerText()).toBe("Count-in…");
      const tempo = c.display.locator(".preview-tempo");
      expect(await tempo.getAttribute("title")).toBe("Authored ♩ = 120");
      expect(await c.stop.isEnabled()).toBe(true);
      expect(await c.loop.isDisabled()).toBe(true);
      expect(await c.speed.isDisabled()).toBe(true);
      if (viewport.width === 720) {
        expect(await c.disclosure.isDisabled()).toBe(true);
        expect(await c.disclosure.getAttribute("aria-description")).toBe("Count-in on. Metronome on.");
      } else {
        expect(await c.count.isDisabled()).toBe(true);
        expect(await c.metronome.isDisabled()).toBe(true);
      }
      if ((await c.follow.getAttribute("aria-pressed")) !== "true") await c.follow.click();
      expect(await c.follow.getAttribute("aria-pressed")).toBe("true");
      for (let beat = 0; beat < 4; beat += 1) {
        await clock.tick(lead + beat * rate);
        await expect.poll(() => c.position.innerText()).toBe(`Count ${beat + 1} / 4`);
        expect(await headerHeight(), `toolbar height while counting at ${viewport.width}px`).toBe(stoppedHeight);
        expect(await c.position.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
        expect(await c.display.getByRole("progressbar").count()).toBe(0);
        expect(await c.display.locator(".preview-time, .preview-length").count()).toBe(0);
        expect(await page.locator(".score-playhead").count()).toBe(0);
        expect(await page.locator(".playback-page").isVisible()).toBe(false);
        expect(await c.display.locator(".preview-scope").getAttribute("title")).toBe("Loop 1 · All tracks");
        expect(await c.display.locator(".preview-meter").getAttribute("title")).toBe("Count-in meter 4/4");
        if (viewport.width === 720) {
          expect(await tempo.innerText()).toContain("Score 120");
          expect(await tempo.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
        }
      }
      await capture("count");
      const origin = lead + 4 * rate;
      expect((await clock.runs())[1]?.starts.map(({ kind, frame }) => [kind, frame])).toEqual(
        [0, 1, 2, 3].map((beat) => ["click", lead + beat * rate]),
      );
      await clock.tick(origin);
      await expect.poll(() => tempo.getAttribute("title")).toBe("♩ = 60");
      expect(await c.position.innerText()).toBe("Bar 1");
      expect(await c.display.getByRole("progressbar").count()).toBe(1);
      expect(await c.display.locator(".preview-meter").getAttribute("title")).toBe("Meter 4/4");
      await capture("playing");
      for (let beat = 1; beat <= 4; beat += 1) await clock.tick(origin + beat * rate);
      const attacks = (await clock.runs())[1]?.starts ?? [];
      const click = attacks.filter(({ kind }) => kind === "click");
      expect(click.map(({ frame }) => frame)).toEqual(Array.from({ length: 9 }, (_, i) => lead + i * rate));
      expect(click[0]?.amplitude).toBe(click[4]?.amplitude);
      expect(click[4]?.amplitude).toBe(click[8]?.amplitude);
      expect(click[1]?.amplitude).toBeLessThan(click[4]?.amplitude ?? 0);
      expect(attacks.filter(({ kind }) => kind === "guitar").map(({ frame }) => frame)).toEqual([
        origin,
        origin,
        origin + rate,
        origin + 4 * rate,
        origin + 4 * rate,
      ]);
      expect(await c.position.innerText()).toBe("Bar 1");
      expect(calls.previews.map(({ practice }) => practice)).toEqual(
        Array.from({ length: 2 }, () => ({ percent: 50, startBar: 1, throughBar: 1, click: "both" })),
      );
      expect(calls.reads).toEqual([]);
      expect(calls.writes).toEqual([]);
      await c.stop.click();
      expect(await c.speed.inputValue()).toBe("50");
      expect(await window.text()).toBe(caret);
      expect((await clock.runs()).every(({ closed }) => closed)).toBe(true);

      await c.speed.selectOption("100");
      await c.play.click();
      await expect.poll(() => c.position.innerText()).toBe("Count-in…");
      for (let beat = 0; beat <= 4; beat += 1) await clock.tick(lead + (beat * rate) / 2);
      await expect.poll(() => tempo.getAttribute("title")).toBe("♩ = 120");
      expect(await c.position.innerText()).toBe("Bar 1");
      await c.stop.click();
      expect(window.complaints).toEqual([]);
    } finally {
      await page.close();
    }
  },
);

test("explicit navigation can read a new page during the count while Follow waits", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await window.goTo(16);
    await window.change("0");
    const clock = await silentClock(page, 48_000);
    const c = controls(page);
    const calls = requests(page);
    const scroll = () => c.sheet.evaluate(({ scrollLeft, scrollTop }) => [scrollLeft, scrollTop]);
    const initial = await scroll();
    await c.count.click();
    await c.loop.click();
    await c.play.click();
    await expect.poll(() => c.position.innerText()).toBe("Count-in…");
    if ((await c.follow.getAttribute("aria-pressed")) !== "true") await c.follow.click();
    await clock.tick(1_440);
    await expect.poll(() => c.position.innerText()).toBe("Count 1 / 4");
    expect(await scroll()).toEqual(initial);
    expect(calls.reads).toEqual([]);

    await page.getByRole("button", { name: "Next bar", exact: true }).click();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 17, beat 1,/);
    expect(calls.reads).toEqual([expect.objectContaining({ caret: { number: 17, onset: "first" }, count: 16 })]);
    expect(await c.position.innerText()).toBe("Count 1 / 4");
    expect(await c.display.locator(".preview-scope").getAttribute("title")).toBe("Loop 16 · All tracks");
    const navigated = await scroll();
    await clock.tick(25_440);
    await expect.poll(() => c.position.innerText()).toBe("Count 2 / 4");
    expect(await scroll()).toEqual(navigated);
    expect(calls.reads).toHaveLength(1);
    expect(await page.locator(".score-playhead").count()).toBe(0);
    expect(await page.locator(".playback-page").isVisible()).toBe(false);
    await c.stop.click();
    expect(await c.position.innerText()).toBe("Bar 17 · Beat 1");
    expect(await window.caretInSight()).toBe(true);
    expect(calls.writes).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("tab activation retires the disclosure and a delayed start while keeping each score's choices", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  let release = () => {};
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  try {
    const original = page.getByRole("tablist", { name: "Open scores" }).getByRole("tab", { selected: true });
    const first = await original.getAttribute("data-document");
    const oldTab = page.locator(`[role="tab"][data-document="${first}"]`);
    await window.choose("guitarDuo");
    const duo = page.getByRole("tab", { name: /Guitar duo/ });
    const c = controls(page);
    const clock = await silentClock(page, 48_000);
    const calls = requests(page);
    let fetched = false;
    let delivered = false;
    await page.route("**/session", async (route) => {
      if (route.request().postDataJSON().call !== "preview") return route.continue();
      const response = await route.fetch();
      fetched = true;
      await wait;
      await route.fulfill({ response });
      delivered = true;
    });

    await c.disclosure.click();
    await c.count.click();
    await oldTab.click();
    expect(await c.disclosure.getAttribute("aria-expanded")).toBe("false");
    expect(await c.disclosure.getAttribute("aria-description")).toBe("Count-in off. Metronome off.");
    await duo.click();
    expect(await c.disclosure.getAttribute("aria-description")).toBe("Count-in on. Metronome off.");
    expect(await c.disclosure.getAttribute("aria-expanded")).toBe("false");
    const duoCaret = await window.text();
    await c.disclosure.click();
    await c.play.click();
    await expect.poll(() => fetched).toBe(true);
    expect(await c.position.innerText()).toBe("Starting…");
    expect(await c.disclosure.getAttribute("aria-expanded")).toBe("false");
    expect(await c.disclosure.isDisabled()).toBe(true);

    await oldTab.click();
    expect(await c.disclosure.isEnabled()).toBe(true);
    const oldCaret = await window.text();
    release();
    await expect.poll(() => delivered).toBe(true);
    await window.settle();
    expect(await window.text()).toBe(oldCaret);
    expect(await window.hasFocus()).toBe(true);
    expect(await c.stop.count()).toBe(0);
    expect(await c.position.innerText()).toBe("Bar 1");
    expect(await clock.runs()).toEqual([{ starts: [], closed: true }]);
    expect(await page.getByRole("alert").count()).toBe(0);
    expect(await page.locator(".score-playhead").count()).toBe(0);
    expect(await page.locator(".playback-page").isVisible()).toBe(false);

    await duo.click();
    expect(await c.disclosure.getAttribute("aria-description")).toBe("Count-in on. Metronome off.");
    expect(await c.disclosure.getAttribute("aria-expanded")).toBe("false");
    expect(await window.text()).toBe(duoCaret);
    expect(await window.caretInSight()).toBe(true);
    expect(calls.previews.map(({ practice }) => practice)).toEqual([
      { percent: 100, startBar: 1, throughBar: null, click: "countIn" },
    ]);
    expect(calls.writes).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await page.close();
  }
});

function focused(control: Locator) {
  return control.evaluate((node) => node === document.activeElement);
}

test.each([1, 2])("the practice controls fit the frame at %sx and restore keyboard focus", async (scale) => {
  const window = await desk.open({ width: 720, height: 480, scale });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const c = controls(page);
    const next = page.getByRole("button", { name: "Next bar", exact: true });
    await next.focus();
    await page.keyboard.press("Tab");
    expect(await focused(c.disclosure)).toBe(true);
    await page.keyboard.press("Enter");
    expect(await focused(c.count)).toBe(true);
    await page.keyboard.press("Space");
    expect(await c.count.getAttribute("aria-pressed")).toBe("true");
    await page.keyboard.press("Tab");
    expect(await focused(c.metronome)).toBe(true);
    await page.keyboard.press("Space");
    expect(await c.metronome.getAttribute("aria-pressed")).toBe("true");
    const popup = c.display.getByRole("group", { name: "Practice tools", exact: true });
    expect(
      await popup.evaluate((container) => {
        const area = container.getBoundingClientRect();
        return (
          area.left >= 0 &&
          area.right <= innerWidth &&
          area.bottom <= innerHeight &&
          Array.from(container.querySelectorAll("button")).every((button) => {
            const box = button.getBoundingClientRect();
            const hit = document.elementFromPoint((box.left + box.right) / 2, (box.top + box.bottom) / 2);
            return (
              button.contains(hit) &&
              box.left >= area.left &&
              box.right <= area.right &&
              box.top >= area.top &&
              box.bottom <= area.bottom
            );
          })
        );
      }),
    ).toBe(true);
    await page.keyboard.press("Escape");
    expect(await popup.count()).toBe(0);
    expect(await focused(c.disclosure)).toBe(true);

    await page.keyboard.press("Enter");
    await c.speed.focus();
    expect(await popup.count()).toBe(0);
    expect(await focused(c.speed)).toBe(true);
    await c.loop.click();
    const widths = [720, 781, 850, 851, 960, 1280, 1668];
    for (const width of widths) {
      await page.setViewportSize({ width, height: 900 });
      if (width <= 880) {
        expect(await c.disclosure.isVisible()).toBe(true);
        expect(await c.disclosure.getAttribute("aria-description")).toBe("Count-in on. Metronome on.");
      } else {
        await expect.poll(() => c.count.isVisible()).toBe(true);
        expect(await c.count.getAttribute("aria-pressed")).toBe("true");
        expect(await c.metronome.getAttribute("aria-pressed")).toBe("true");
        await next.focus();
        await page.keyboard.press("Tab");
        expect(await focused(c.count)).toBe(true);
        await page.keyboard.press("Tab");
        expect(await focused(c.metronome)).toBe(true);
        await page.keyboard.press("Tab");
        expect(await focused(c.loop)).toBe(true);
        expect(
          await c.count.evaluate((button) => {
            const color = (value: string) => {
              const channels = value
                .match(/[\d.]+/g)
                ?.slice(0, 3)
                .map((part) => {
                  const signal = Number(part) / 255;
                  return signal <= 0.04045 ? signal / 12.92 : ((signal + 0.055) / 1.055) ** 2.4;
                });
              const [red, green, blue] = channels ?? [];
              if (red === undefined || green === undefined || blue === undefined) return undefined;
              return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
            };
            const style = getComputedStyle(button);
            const light = color(style.color);
            const dark = color(style.backgroundColor);
            if (light === undefined || dark === undefined) throw new Error("Missing practice control colors.");
            return (Math.max(light, dark) + 0.05) / (Math.min(light, dark) + 0.05);
          }),
        ).toBeGreaterThan(4.5);
      }
      expect(
        await c.display.evaluate((display) => {
          const bounds = display.getBoundingClientRect();
          return Array.from(
            display.querySelectorAll(".practice-tools > button, .preview-source, .preview-scope"),
          ).flatMap((child) => {
            const box = child.getBoundingClientRect();
            const fits =
              box.left >= bounds.left - 0.5 &&
              box.right <= bounds.right + 0.5 &&
              box.top >= bounds.top - 0.5 &&
              box.bottom <= bounds.bottom + 0.5 &&
              child.scrollWidth <= child.clientWidth;
            return fits
              ? []
              : [
                  {
                    name: child.getAttribute("aria-label") ?? child.className,
                    content: [child.clientWidth, child.scrollWidth],
                    size: [box.width, box.height],
                    at: [box.left - bounds.left, box.top - bounds.top],
                    display: [bounds.width, bounds.height],
                  },
                ];
          });
        }),
        `preview display at ${width}px`,
      ).toEqual([]);
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
      expect(await c.display.locator(".preview-scope").getAttribute("title")).toBe("Loop 1 · All tracks");
      expect(await c.display.locator(".preview-meter").getAttribute("title")).toBe("Meter 4/4");
    }
    expect(await c.speed.inputValue()).toBe("100");
    const clock = await silentClock(page, 48_000);
    await c.play.click();
    await expect.poll(() => c.position.innerText()).toBe("Count-in…");
    for (const beat of [1_440, 25_440, 49_440, 73_440]) await clock.tick(beat);
    await expect.poll(() => c.position.innerText()).toBe("Count 4 / 4");
    for (const width of widths) {
      await page.setViewportSize({ width, height: 900 });
      if (width <= 880) await expect.poll(() => c.disclosure.isDisabled()).toBe(true);
      else {
        await expect.poll(() => c.count.isDisabled()).toBe(true);
        expect(await c.metronome.isDisabled()).toBe(true);
      }
      expect(await c.position.innerText()).toBe("Count 4 / 4");
      expect(await c.position.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
      expect(await c.stop.isEnabled()).toBe(true);
      expect(await c.loop.isDisabled()).toBe(true);
      expect(await c.speed.inputValue()).toBe("100");
      expect(await c.display.locator(".preview-meter").getAttribute("title")).toBe("Count-in meter 4/4");
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
    }
    await c.stop.click();
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

const guitarExercise = () =>
  readFile(new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url), "utf8");

/** Opens an original exercise through the visible import review and its real worker. */
async function importExercise(page: Page, name: string, xml: string) {
  const original = await page
    .locator('.document-tab-list [role=tab][aria-selected="true"]')
    .getAttribute("data-document");
  const [chooser] = await Promise.all([
    page.waitForEvent("filechooser"),
    page.getByRole("button", { name: "Import score…", exact: true }).click(),
  ]);
  await chooser.setFiles({ name, mimeType: "application/xml", buffer: Buffer.from(xml) });
  const review = page.getByRole("region", { name: "Review score import" });
  await review.getByText(name, { exact: true }).waitFor();
  const [response] = await Promise.all([
    page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/session/import" &&
        response.request().postDataJSON()?.call === "importAccept",
    ),
    review.getByRole("button", { name: "Open imported score", exact: true }).click(),
  ]);
  const result = (await response.json()) as { ok?: ImportAccepted };
  const imported = result.ok?.page?.score;
  if (!original || !imported) throw new Error("Missing practice document identities.");
  return { original, imported };
}

async function meterStrip(page: Page) {
  return page.getByRole("region", { name: "Score document", exact: true }).evaluate((strip) => {
    const measure = (element: Element) => {
      const box = element.getBoundingClientRect();
      let left = Math.max(0, box.left);
      let right = Math.min(innerWidth, box.right);
      let top = Math.max(0, box.top);
      let bottom = Math.min(innerHeight, box.bottom);
      for (let ancestor = element.parentElement; ancestor; ancestor = ancestor.parentElement) {
        const { overflowX, overflowY } = getComputedStyle(ancestor);
        const area = ancestor.getBoundingClientRect();
        if (/^(auto|scroll|hidden|clip)$/u.test(overflowX)) {
          left = Math.max(left, area.left + ancestor.clientLeft);
          right = Math.min(right, area.left + ancestor.clientLeft + ancestor.clientWidth);
        }
        if (/^(auto|scroll|hidden|clip)$/u.test(overflowY)) {
          top = Math.max(top, area.top + ancestor.clientTop);
          bottom = Math.min(bottom, area.top + ancestor.clientTop + ancestor.clientHeight);
        }
      }
      const x = (box.left + box.right) / 2;
      const y = (box.top + box.bottom) / 2;
      return {
        x,
        y,
        visibleWidth: Math.max(0, right - left),
        fullyVisible: right - left >= box.width - 1 && bottom - top >= box.height - 1,
        hittable: element.contains(document.elementFromPoint(x, y)),
      };
    };
    const alert = strip.querySelector(':scope > .song-feedback[role="alert"]');
    return {
      tabs: [...strip.querySelectorAll(".document-tab-list [role=tab]")].map((tab) => ({
        ...measure(tab),
        session: tab.getAttribute("data-document"),
      })),
      message: alert && {
        ...measure(alert),
        text: alert.textContent,
        clipped: alert.scrollHeight > alert.clientHeight + 1,
      },
      noHorizontalOverflow:
        strip.scrollWidth <= strip.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth + 1,
      wrap: getComputedStyle(strip).flexWrap,
    };
  });
}

test.each([
  { width: 1280, height: 800, scale: 1 },
  { width: 720, height: 480, scale: 1 },
  { width: 720, height: 480, scale: 2 },
])(
  "the real host refuses clicks in 2/2 and the score plays with both tools off at $width px ($scale×)",
  async (viewport) => {
    const window = await desk.open(viewport);
    const { page } = window;
    try {
      // The fixture is a single original open E and three rests. All four quarters also fill a 2/2 bar.
      const cut = (await guitarExercise())
        .replace("<beats>4</beats>", "<beats>2</beats>")
        .replace("<beat-type>4</beat-type>", "<beat-type>2</beat-type>");
      const { original, imported } = await importExercise(page, "two-half-exercise.musicxml", cut);
      await window.settle();
      const c = controls(page);
      const meter = c.display.locator(".preview-meter");
      await expect.poll(() => meter.getAttribute("title")).toBe("Meter 2/2");
      const clock = await silentClock(page, 48_000);
      const calls = requests(page);
      const compact = viewport.width === 720;
      const revealTools = async () => {
        if (compact) await c.disclosure.click();
      };
      const dismissTools = async () => {
        if (compact) await page.keyboard.press("Escape");
      };
      const before = await meterStrip(page);
      expect(before).toMatchObject({ wrap: "nowrap", message: null, noHorizontalOverflow: true });

      await revealTools();
      await c.metronome.click();
      expect(await c.metronome.getAttribute("aria-pressed")).toBe("true");
      await dismissTools();
      await c.play.click();
      const alert = page.getByRole("region", { name: "Score document", exact: true }).getByRole("alert");
      const expected =
        "Bar 1 needs an explicit, full 2/4, 3/4, 4/4, 6/8, 9/8 or 12/8 measure for practice clicks. Choose another start or range.";
      await expect.poll(() => alert.innerText()).toBe(expected);
      expect(await c.position.innerText()).toBe("Bar 1");
      expect(await clock.runs()).toEqual([{ starts: [], closed: true }]);
      const refused = await meterStrip(page);
      const captures = process.env.TOO_LOUD_PRACTICE_CAPTURES;
      const prefix = `practice-meter-${viewport.width}-${viewport.scale}x`;
      if (captures) {
        await page.screenshot({ path: join(captures, `${prefix}-refused.png`) });
        await writeFile(join(captures, `${prefix}-refused.json`), JSON.stringify(refused, null, 2));
      }
      expect(refused.tabs).toHaveLength(2);
      expect(
        refused.tabs.every((tab) => tab.hittable && tab.visibleWidth >= 60),
        JSON.stringify(refused),
      ).toBe(true);
      expect(refused).toMatchObject({
        ...(compact && { wrap: "wrap" }),
        noHorizontalOverflow: true,
        message: { text: expected, fullyVisible: true, clipped: false },
      });

      await revealTools();
      expect(await c.metronome.isEnabled()).toBe(true);
      expect(await c.metronome.getAttribute("aria-pressed")).toBe("true");
      await dismissTools();
      const clickTab = async (session: string) => {
        const tab = (await meterStrip(page)).tabs.find((item) => item.session === session);
        if (!tab) throw new Error("Missing addressed practice tab.");
        expect(tab.hittable).toBe(true);
        await page.mouse.click(tab.x, tab.y);
        await expect
          .poll(() => page.locator(`[role=tab][data-document="${session}"]`).getAttribute("aria-selected"))
          .toBe("true");
        await window.settle();
      };
      await clickTab(original);
      expect(await alert.count()).toBe(0);
      await clickTab(imported.session);
      expect(await meter.getAttribute("title")).toBe("Meter 2/2");
      expect(await alert.count()).toBe(0);

      await revealTools();
      expect(await c.metronome.getAttribute("aria-pressed")).toBe("true");
      await c.metronome.click();
      await dismissTools();
      await c.play.click();
      await expect.poll(() => c.stop.isVisible()).toBe(true);
      await expect.poll(() => c.position.innerText()).toBe("Bar 1");
      expect(await meter.getAttribute("title")).toBe("Meter 2/2");
      expect(await alert.count()).toBe(0);
      const legacy = { call: "preview", session: imported.session, revision: imported.revision, rate: 48_000 };
      expect(calls.previews).toEqual([
        { ...legacy, practice: { click: "metronome", percent: 100, startBar: 1, throughBar: null } },
        legacy,
      ]);
      expect((await clock.runs())[1]?.starts.map(({ kind }) => kind)).toEqual(["guitar"]);
      expect(calls.writes).toEqual([]);
      await c.stop.click();
      const recovered = await meterStrip(page);
      expect(recovered).toMatchObject({ wrap: "nowrap", message: null, noHorizontalOverflow: true });
      expect(recovered.tabs.every((tab) => tab.hittable && tab.visibleWidth >= 60)).toBe(true);
      if (captures) {
        await page.screenshot({ path: join(captures, `${prefix}-recovered.png`) });
        await writeFile(join(captures, `${prefix}-recovered.json`), JSON.stringify(recovered, null, 2));
      }
      expect(window.complaints).toEqual([]);
    } finally {
      await page.close();
    }
  },
);

/** Fills both bars with eighths, with an attack at each downbeat. */
async function laterCompoundExercise(beats: 9 | 12) {
  const xml = (await guitarExercise())
    .replace("<divisions>1</divisions>", "<divisions>2</divisions>")
    .replaceAll("<type>quarter</type>", "<type>eighth</type>");
  const note = xml.match(/<note>[\s\S]*?<\/note>/)?.[0];
  if (!note) throw new Error("Missing synthetic attack.");
  const rest = "<note><rest/><duration>1</duration><voice>1</voice><type>eighth</type></note>";
  const firstNotes = note + rest.repeat(7);
  const secondMeasure = `<measure number="2"><attributes><time><beats>${beats}</beats><beat-type>8</beat-type></time></attributes>${note}${rest.repeat(beats - 1)}</measure>`;
  return xml.replace(/<note>[\s\S]*?<\/measure>/, `${firstNotes}</measure>${secondMeasure}`);
}

/** Retimes the original exercise's bar by keeping only the rests that fit. */
async function exerciseIn(beats: number, unit: 4 | 8) {
  const rest = "<note><rest/><duration>1</duration><voice>1</voice><type>quarter</type></note>";
  let xml = (await guitarExercise())
    .replace("<beats>4</beats>", `<beats>${beats}</beats>`)
    .replace("<beat-type>4</beat-type>", `<beat-type>${unit}</beat-type>`);
  for (let quarter = (beats * 4) / unit; quarter < 4; quarter += 1) xml = xml.replace(rest, "");
  return xml;
}

// At 50% a quarter lasts one second. The count takes one full bar after the usual audio lead.
const countedFrames = [
  { written: 2, unit: 4, rate: 44_100, count: [1_323, 45_423], bar: [89_523, 133_623], repeat: 177_723 },
  { written: 2, unit: 4, rate: 48_000, count: [1_440, 49_440], bar: [97_440, 145_440], repeat: 193_440 },
  {
    written: 3,
    unit: 4,
    rate: 44_100,
    count: [1_323, 45_423, 89_523],
    bar: [133_623, 177_723, 221_823],
    repeat: 265_923,
  },
  {
    written: 3,
    unit: 4,
    rate: 48_000,
    count: [1_440, 49_440, 97_440],
    bar: [145_440, 193_440, 241_440],
    repeat: 289_440,
  },
  { written: 6, unit: 8, rate: 44_100, count: [1_323, 67_473], bar: [133_623, 199_773], repeat: 265_923 },
  { written: 6, unit: 8, rate: 48_000, count: [1_440, 73_440], bar: [145_440, 217_440], repeat: 289_440 },
] as const;

test.each(
  [
    { width: 1280, height: 800, scale: 1 },
    { width: 720, height: 480, scale: 1 },
    { width: 720, height: 480, scale: 2 },
  ].flatMap((viewport) => countedFrames.map((frames) => ({ ...viewport, ...frames }))),
)(
  "an imported $written/$unit bar counts once, and Stop or another tab ends the count at $rate Hz and $width px ($scale×)",
  async ({ written, unit, rate, count, bar, repeat, ...viewport }) => {
    const window = await desk.open(viewport);
    const { page } = window;
    try {
      const beats = count.length;
      const xml = await exerciseIn(written, unit);
      const { original, imported } = await importExercise(page, `meter-exercise-${written}-${unit}.musicxml`, xml);
      await window.settle();
      const c = controls(page);
      const meter = c.display.locator(".preview-meter");
      const tempo = c.display.locator(".preview-tempo");
      const signature = `${written}/${unit}`;
      await expect.poll(() => meter.getAttribute("title")).toBe(`Meter ${signature}`);
      expect(await tempo.getAttribute("title")).toBe("♩ = 120");
      const clock = await silentClock(page, rate);
      const calls = requests(page);
      const caret = await window.text();
      const compact = viewport.width === 720;
      const headerHeight = () => page.locator("header.bar").evaluate((node) => node.getBoundingClientRect().height);
      const stoppedHeight = await headerHeight();
      if (compact) await c.disclosure.click();
      await c.count.click();
      await c.metronome.click();
      if (compact) await page.keyboard.press("Escape");
      await c.loop.click();
      await c.speed.selectOption("50");

      await c.play.click();
      await expect.poll(() => c.position.innerText()).toBe("Count-in…");
      expect(await meter.getAttribute("title")).toBe(`Count-in meter ${signature}`);
      expect(await tempo.getAttribute("title")).toBe("Authored ♩ = 120");
      await clock.tick(count[0]);
      await clock.tick(count[1]);
      await expect.poll(() => c.position.innerText()).toBe(`Count 2 / ${beats}`);
      await c.stop.click();
      await expect.poll(() => c.play.isVisible()).toBe(true);
      expect(await c.position.innerText()).toBe("Bar 1");
      expect(await meter.getAttribute("title")).toBe(`Meter ${signature}`);
      expect(await c.display.getByRole("status").count()).toBe(0);

      const showTab = async (session: string) => {
        await page.locator(`[role=tab][data-document="${session}"]`).click();
        await window.settle();
        expect(await c.stop.count()).toBe(0);
        expect(await c.position.innerText()).toBe("Bar 1");
        expect(await c.display.getByRole("status").count()).toBe(0);
      };
      await c.play.click();
      await expect.poll(() => c.position.innerText()).toBe("Count-in…");
      await clock.tick(count[0]);
      await expect.poll(() => c.position.innerText()).toBe(`Count 1 / ${beats}`);
      await showTab(original);
      expect(await meter.getAttribute("title")).toBe("Meter 4/4");
      await showTab(imported.session);
      expect(await meter.getAttribute("title")).toBe(`Meter ${signature}`);

      await c.play.click();
      await expect.poll(() => c.position.innerText()).toBe("Count-in…");
      expect(await meter.innerText()).toContain(signature);
      for (const [index, frame] of count.entries()) {
        await clock.tick(frame);
        await expect.poll(() => c.position.innerText()).toBe(`Count ${index + 1} / ${beats}`);
        expect(await meter.getAttribute("title")).toBe(`Count-in meter ${signature}`);
        expect(await headerHeight()).toBe(stoppedHeight);
        expect(await c.display.getByRole("progressbar").count()).toBe(0);
        for (const part of [c.position, meter]) {
          expect(await part.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
        }
      }
      const captures = process.env.TOO_LOUD_PRACTICE_CAPTURES;
      const name = unit === 8 ? "six-eight" : beats === 2 ? "two-four" : "three-four";
      const prefix = `practice-${name}-${rate}-${viewport.width}-${viewport.scale}x`;
      if (captures) await page.screenshot({ path: join(captures, `${prefix}-count.png`) });
      for (const frame of [...bar, repeat]) {
        await clock.tick(frame);
        await expect.poll(() => tempo.getAttribute("title")).toBe("♩ = 60");
        expect(await c.position.innerText()).toBe("Bar 1");
        expect(await meter.getAttribute("title")).toBe(`Meter ${signature}`);
        expect(await c.display.getByRole("status").count()).toBe(0);
      }
      const runs = await clock.runs();
      expect(runs).toMatchObject([
        { starts: count.slice(0, 2).map((frame) => ({ kind: "click", frame })), closed: true },
        { starts: count.slice(0, 1).map((frame) => ({ kind: "click", frame })), closed: true },
        { closed: false },
      ]);
      const starts = runs[2]?.starts ?? [];
      if (captures) {
        await page.screenshot({ path: join(captures, `${prefix}-playing.png`) });
        await writeFile(join(captures, `${prefix}.json`), JSON.stringify({ rate, starts }, null, 2));
      }
      const click = starts.filter(({ kind }) => kind === "click");
      expect(click.map(({ frame }) => frame)).toEqual([...count, ...bar, repeat]);
      expect(starts.filter(({ kind }) => kind === "guitar").map(({ frame }) => frame)).toEqual([bar[0], repeat]);
      const accent = Math.max(...click.map(({ amplitude }) => amplitude));
      expect(click.filter(({ amplitude }) => amplitude === accent).map(({ frame }) => frame)).toEqual([
        count[0],
        bar[0],
        repeat,
      ]);
      expect(calls.previews.map(({ practice }) => practice)).toEqual(
        Array.from({ length: 3 }, () => ({ percent: 50, startBar: 1, throughBar: 1, click: "both" })),
      );
      expect(calls.writes).toEqual([]);
      await c.stop.click();
      expect(await window.text()).toBe(caret);
      expect((await clock.runs()).every(({ closed }) => closed)).toBe(true);
      expect(await page.getByRole("alert").count()).toBe(0);
      expect(window.complaints).toEqual([]);
    } finally {
      await page.close();
    }
  },
);

test.each([
  {
    written: 9,
    count: [1_440, 73_440, 145_440],
    metronome: [217_440, 289_440, 361_440],
    wrap: 433_440,
  },
  {
    written: 12,
    count: [1_440, 73_440, 145_440, 217_440],
    metronome: [289_440, 361_440, 433_440, 505_440],
    wrap: 577_440,
  },
] as const)(
  "a selected $written/8 bar counts once with its written meter and loops at its exclusive edge",
  async ({ written, count, metronome, wrap }) => {
    const window = await desk.open({ width: 720, height: 480, scale: 2 });
    const { page } = window;
    try {
      const { imported } = await importExercise(
        page,
        `compound-${written}-exercise.musicxml`,
        await laterCompoundExercise(written),
      );
      await window.settle();
      const c = controls(page);
      const meter = c.display.locator(".preview-meter");
      expect(await meter.getAttribute("title")).toBe("Meter 4/4");
      await window.goTo(2);
      const caret = await window.text();
      expect(caret).toMatch(/^Bar 2, beat 1,/);
      const signature = `${written}/8`;
      expect(await meter.getAttribute("title")).toBe(`Meter ${signature}`);
      const clock = await silentClock(page, 48_000);
      const calls = requests(page);
      const height = () => page.locator("header.bar").evaluate((node) => node.getBoundingClientRect().height);
      const stoppedHeight = await height();
      await c.disclosure.click();
      await c.count.click();
      await c.metronome.click();
      await page.keyboard.press("Escape");
      await c.loop.click();
      await c.speed.selectOption("50");
      await c.play.click();
      await expect.poll(() => c.position.innerText()).toBe("Count-in…");
      expect(calls.previews).toEqual([
        {
          call: "preview",
          session: imported.session,
          revision: imported.revision,
          rate: 48_000,
          practice: { percent: 50, startBar: 2, throughBar: 2, click: "both" },
        },
      ]);
      for (const [index, frame] of count.entries()) {
        await clock.tick(frame);
        await expect.poll(() => c.position.innerText()).toBe(`Count ${index + 1} / ${count.length}`);
        expect(await meter.innerText()).toContain(signature);
        expect(await meter.getAttribute("title")).toBe(`Count-in meter ${signature}`);
        expect(await height()).toBe(stoppedHeight);
        expect(await c.display.getByRole("progressbar").count()).toBe(0);
        for (const part of [c.position, meter]) {
          expect(await part.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
        }
      }
      expect((await meterStrip(page)).noHorizontalOverflow).toBe(true);
      await clock.tick(metronome[0] - 1);
      expect(await c.position.innerText()).toBe(`Count ${count.length} / ${count.length}`);
      for (const frame of [...metronome, wrap - 1, wrap]) {
        await clock.tick(frame);
        await expect.poll(() => c.position.innerText()).toBe("Bar 2");
        expect(await meter.getAttribute("title")).toBe(`Meter ${signature}`);
        expect(await c.display.getByRole("status").count()).toBe(0);
      }
      const starts = (await clock.runs())[0]?.starts ?? [];
      const clicks = starts.filter(({ kind }) => kind === "click");
      expect(clicks.map(({ frame }) => frame)).toEqual([...count, ...metronome, wrap]);
      expect(starts.filter(({ kind }) => kind === "guitar").map(({ frame }) => frame)).toEqual([metronome[0], wrap]);
      const accent = Math.max(...clicks.map(({ amplitude }) => amplitude));
      expect(clicks.filter(({ amplitude }) => amplitude === accent).map(({ frame }) => frame)).toEqual([
        count[0],
        metronome[0],
        wrap,
      ]);
      await c.stop.click();
      expect(await window.text()).toBe(caret);
      expect(await meter.getAttribute("title")).toBe(`Meter ${signature}`);
      expect(await c.display.getByRole("status").count()).toBe(0);
      expect((await clock.runs())[0]?.closed).toBe(true);

      await c.play.click();
      await expect.poll(() => c.position.innerText()).toBe("Count-in…");
      await clock.tick(count[0]);
      await expect.poll(() => c.position.innerText()).toBe(`Count 1 / ${count.length}`);
      await c.stop.click();
      expect(await window.text()).toBe(caret);
      expect(await meter.getAttribute("title")).toBe(`Meter ${signature}`);
      expect(await c.display.getByRole("status").count()).toBe(0);
      expect((await clock.runs())[1]).toMatchObject({
        starts: [{ kind: "click", frame: count[0] }],
        closed: true,
      });
      expect(calls.writes).toEqual([]);
      expect(window.complaints).toEqual([]);
    } finally {
      await page.close();
    }
  },
);

test("a valid two-pulse count displays an unavailable meter when the preview context is absent", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    await importExercise(page, "compound-exercise.musicxml", await exerciseIn(6, 8));
    await window.settle();
    await page.route("**/session", async (route) => {
      if (route.request().postDataJSON().call !== "preview") return route.continue();
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok: Preview };
      const { context: _context, ...withoutContext } = ok;
      await route.fulfill({ response, json: { ok: withoutContext } });
    });
    const c = controls(page);
    const meter = c.display.locator(".preview-meter");
    const clock = await silentClock(page, 48_000);
    await c.count.click();
    await c.metronome.click();
    await c.speed.selectOption("50");
    await c.play.click();
    await expect.poll(() => c.position.innerText()).toBe("Count-in…");
    for (const [index, frame] of [1_440, 73_440].entries()) {
      await clock.tick(frame);
      await expect.poll(() => c.position.innerText()).toBe(`Count ${index + 1} / 2`);
      expect(await meter.getAttribute("title")).toBe("Meter unavailable");
      expect(await meter.innerText()).toContain("—");
    }
    await clock.tick(145_440);
    await expect.poll(() => c.position.innerText()).toBe("Bar 1");
    expect(await c.display.getByRole("status").count()).toBe(0);
    expect((await clock.runs())[0]?.starts.map(({ kind, frame }) => [kind, frame])).toEqual([
      ["click", 1_440],
      ["click", 73_440],
      ["click", 145_440],
      ["guitar", 145_440],
    ]);
    await c.stop.click();
    expect(await meter.getAttribute("title")).toBe("Meter 6/8");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test.each([1, 2])("keyboard focus follows the practice controls across the breakpoint at %sx", async (scale) => {
  const window = await desk.open({ width: 881, height: 715, scale });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const c = controls(page);
    const calls = requests(page);
    const captures = process.env.TOO_LOUD_PRACTICE_CAPTURES;
    const next = page.getByRole("button", { name: "Next bar", exact: true });
    const resize = async (width: 880 | 881) => {
      await page.setViewportSize({ width, height: 715 });
      const label = width === 880 ? "Practice tools" : "Count-in";
      await page.locator(`.practice-tools > button[aria-label="${label}"]`).waitFor();
    };
    await c.sheet.focus();
    await page.keyboard.press("2");
    const draft = page.locator(".caret.typing");
    await expect.poll(() => draft.innerText()).toBe("2");
    const caret = await window.text();
    for (const [choice, tabs] of [
      [c.count, 1],
      [c.metronome, 2],
    ] as const) {
      await next.focus();
      for (let tab = 0; tab < tabs; tab += 1) await page.keyboard.press("Tab");
      expect(await focused(choice)).toBe(true);
      await resize(880);
      expect(await focused(c.disclosure)).toBe(true);
      expect(await c.disclosure.getAttribute("aria-expanded")).toBe("false");
      if (captures && tabs === 2) {
        await page.screenshot({ path: join(captures, `focus-880-practice-tools-${scale}x.png`) });
      }
      await page.keyboard.press("Enter");
      if (tabs === 2) await page.keyboard.press("Tab");
      expect(await focused(choice)).toBe(true);
      await resize(881);
      expect(await focused(choice)).toBe(true);
      expect(await choice.getAttribute("aria-pressed")).toBe("false");
      if (captures && tabs === 2) {
        await page.screenshot({ path: join(captures, `focus-881-metronome-${scale}x.png`) });
      }
    }

    await resize(880);
    expect(await focused(c.disclosure)).toBe(true);
    await resize(881);
    expect(await focused(c.count)).toBe(true);
    for (const other of [c.speed, c.sheet]) {
      await other.focus();
      await resize(880);
      expect(await focused(other)).toBe(true);
      await resize(881);
      expect(await focused(other)).toBe(true);
    }
    await resize(880);
    expect(await draft.innerText()).toBe("2");
    expect(await window.text()).toBe(caret);

    await c.sheet.focus();
    await page.keyboard.press("Escape");
    await page.keyboard.press("F4");
    const dialog = page.getByRole("dialog", { name: "Check Bar Duration", exact: true });
    const ok = dialog.getByRole("button", { name: "OK", exact: true });
    await expect.poll(() => focused(ok)).toBe(true);
    await resize(881);
    expect(await focused(ok)).toBe(true);
    await resize(880);
    expect(await focused(ok)).toBe(true);
    await page.keyboard.press("Enter");
    expect(await dialog.isVisible()).toBe(false);

    await c.disclosure.focus();
    await page.keyboard.press("Enter");
    await next.click();
    expect(await c.disclosure.getAttribute("aria-expanded")).toBe("false");
    expect(await focused(c.disclosure)).toBe(true);
    expect(calls.writes).toEqual([]);
    expect(calls.previews).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test.each([
  { width: 880, origin: "open popup" },
  { width: 880, origin: "closed trigger" },
  { width: 881, origin: "inline switch" },
] as const)("pointer Play transfers owned focus from the $origin only after a start", async ({ width, origin }) => {
  const window = await desk.open({ width, height: 715 });
  const { page } = window;
  let answer = () => {};
  try {
    await window.choose("guitarDuo");
    const c = controls(page);
    const owner = origin === "closed trigger" ? c.disclosure : c.count;
    const calls = requests(page);
    const clock = await silentClock(page, 48_000);
    const focusOwner = async () => {
      if (origin === "inline switch") await c.count.focus();
      else {
        await c.disclosure.focus();
        if (origin === "open popup") await page.keyboard.press("Enter");
      }
      expect(await focused(owner)).toBe(true);
    };

    // Pending fret entry makes Play refuse before acquiring an output.
    await c.sheet.focus();
    await page.keyboard.press("2");
    const draft = page.locator(".caret.typing");
    await expect.poll(() => draft.innerText()).toBe("2");
    await focusOwner();
    await c.play.click();
    await expect.poll(() => page.getByRole("alert").innerText()).toContain("finish the fret");
    expect(await focused(owner)).toBe(true);
    expect(await c.stop.count()).toBe(0);
    expect(await draft.innerText()).toBe("2");
    expect(await clock.runs()).toEqual([]);
    await c.sheet.focus();
    await page.keyboard.press("Escape");

    let received = 0;
    await page.route("**/session", async (route) => {
      if (route.request().postDataJSON().call !== "preview") return route.continue();
      await new Promise<void>((resolve) => {
        answer = resolve;
        received += 1;
      });
      return route.fulfill({ json: { error: { reason: "previewUnavailable", message: "Preview was refused." } } });
    });
    const start = async (number: number) => {
      await c.play.click();
      await expect.poll(() => received).toBe(number);
      expect(await c.stop.isVisible()).toBe(true);
      expect(await c.position.innerText()).toBe("Starting…");
    };

    await focusOwner();
    await start(1);
    expect(await focused(c.stop)).toBe(true);
    if (origin !== "inline switch") {
      expect(await c.disclosure.getAttribute("aria-expanded")).toBe("false");
      expect(await c.disclosure.isDisabled()).toBe(true);
    }
    await page.keyboard.press("Enter");
    await expect.poll(() => c.play.isVisible()).toBe(true);
    expect(await focused(c.play)).toBe(true);
    answer();
    await window.settle();
    expect(await page.getByRole("alert").count()).toBe(0);

    // A genuine start can report a later host error while the same button owns focus.
    await focusOwner();
    await start(2);
    expect(await focused(c.stop)).toBe(true);
    answer();
    await expect.poll(() => page.getByRole("alert").innerText()).toContain("Preview was refused");
    expect(await focused(c.play)).toBe(true);

    // A newer focus owner wins when the pending request reports an error.
    await focusOwner();
    await start(3);
    await c.sheet.focus();
    answer();
    await expect.poll(() => page.getByRole("alert").innerText()).toContain("Preview was refused");
    expect(await focused(c.sheet)).toBe(true);

    await start(4);
    expect(await focused(c.sheet)).toBe(true);
    await c.stop.click();
    answer();
    await window.settle();
    expect(await focused(c.sheet)).toBe(true);
    expect(await clock.runs()).toEqual(Array.from({ length: 4 }, () => ({ starts: [], closed: true })));
    expect(calls.writes).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    answer();
    await page.close();
  }
});
