import { afterAll, beforeAll, expect, test } from "vitest";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

test("the electric score heading and Track inspector open the same tuning dialog", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const score = page.getByRole("region", { name: "Score heading", exact: true });
    const track = page.getByRole("tabpanel", { name: "Track", exact: true });
    const scoreOpener = score.getByRole("button", { name: "Edit tuning from score", exact: true });
    const trackOpener = track.getByRole("button", { name: "Edit tuning", exact: true });
    const dialog = page.getByRole("dialog", { name: "Tuning", exact: true });

    expect(await scoreOpener.count()).toBe(0);
    expect(await trackOpener.count()).toBe(0);
    await window.choose("electricGuitar6");
    const caret = await window.text();
    expect(await scoreOpener.count(), "Electric 6 should offer Edit tuning from score").toBe(1);

    for (const opener of [scoreOpener, trackOpener]) {
      await opener.click();
      await dialog.waitFor();
      expect(await dialog.getByRole("textbox").count()).toBe(6);
      expect(await dialog.getByRole("textbox", { name: "String 1 pitch" }).inputValue()).toBe("E4");
      await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
      expect(await dialog.count()).toBe(0);
      expect(await opener.evaluate((element) => element === document.activeElement)).toBe(true);
      expect(await window.text()).toBe(caret);
    }
    await page.getByRole("application", { name: "Score", exact: true }).focus();
    await window.press("2");
    expect(await scoreOpener.isDisabled()).toBe(true);
    expect(await trackOpener.isDisabled()).toBe(true);
    await window.press("Escape");
    expect(await scoreOpener.isEnabled()).toBe(true);
    expect(await trackOpener.isEnabled()).toBe(true);
    expect(await window.text()).toBe(caret);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

declare global {
  interface Window {
    tuningAudio: {
      active: number;
      peak: number;
      starts: { frequency: number; time: number }[];
      holdResume: boolean;
      releaseResume: (() => void) | null;
    };
  }
}

/** Observe the output graph after a real button gesture without using an audio device. */
function mockTuningOutput() {
  const output: Window["tuningAudio"] = { active: 0, peak: 0, starts: [], holdResume: false, releaseResume: null };
  window.tuningAudio = output;
  const node = () => ({ connect() {}, disconnect() {} });
  class SilentContext {
    state = "suspended";
    currentTime = 0;
    destination = {};
    constructor() {
      output.active++;
      output.peak = Math.max(output.peak, output.active);
    }
    async resume() {
      if (output.holdResume) {
        await new Promise<void>((resolve) => {
          output.releaseResume = resolve;
        });
      }
      if (this.state !== "closed") this.state = "running";
    }
    async close() {
      if (this.state === "closed") return;
      this.state = "closed";
      output.active--;
    }
    createGain() {
      return {
        ...node(),
        gain: { value: 0, setValueAtTime() {}, linearRampToValueAtTime() {} },
      };
    }
    createChannelMerger() {
      return node();
    }
    createOscillator() {
      const frequency = { value: 0 };
      return {
        ...node(),
        frequency,
        start: (time: number) => output.starts.push({ frequency: frequency.value, time }),
        stop() {},
      };
    }
  }
  Object.defineProperty(globalThis, "AudioContext", { value: SilentContext, configurable: true });
}

test("tuning summaries, spelling, and audible gestures follow string numbers without editing the score", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    await page.evaluate(mockTuningOutput);
    await window.togglePane("Inspector");
    await window.choose("electricGuitar6");
    const audio = () =>
      page.evaluate(() => {
        const { active, peak, starts } = globalThis.window.tuningAudio;
        return { active, peak, starts };
      });
    const quiet = await audio();
    expect(quiet).toEqual({ active: 0, peak: 0, starts: [] });
    await window.togglePane("Inspector");
    expect(await audio()).toEqual(quiet);
    const track = page.getByRole("tabpanel", { name: "Track", exact: true });
    const opener = track.getByRole("button", { name: "Edit tuning", exact: true });
    const scoreOpener = page
      .getByRole("region", { name: "Score heading", exact: true })
      .getByRole("button", { name: "Edit tuning from score", exact: true });
    const dialog = page.getByRole("dialog", { name: "Tuning", exact: true });
    const control = (name: string) => dialog.getByRole("button", { name, exact: true });
    const pitch = (string: number) => dialog.getByRole("textbox", { name: `String ${string} pitch`, exact: true });
    const preset = dialog.getByRole("combobox", { name: "Tuning preset", exact: true });
    const caret = await window.text();
    const calls: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const call: string | undefined = request.postDataJSON()?.call;
      if (call === "submit" || call === "preview") calls.push(call);
    });

    const listen = async (play: ReturnType<typeof control>, midi: readonly number[]) => {
      const count = (await audio()).starts.length;
      await play.click();
      await expect.poll(async () => (await audio()).starts.length).toBe(count + midi.length);
      const played = (await audio()).starts.slice(count);
      for (const [index, note] of midi.entries()) {
        expect(played[index]?.frequency).toBeCloseTo(440 * 2 ** ((note - 69) / 12), 4);
      }
      expect(played.every(({ time }, index) => index === 0 || time > (played[index - 1]?.time ?? Infinity))).toBe(true);
    };

    const standard = "E2 A2 D3 G3 B3 E4";
    expect((await opener.innerText()).replace(/\s+/gu, " ")).toContain(standard);
    expect((await scoreOpener.innerText()).replace(/\s+/gu, " ")).toContain(standard);
    await scoreOpener.click();
    await dialog.waitFor();
    await window.settle();
    expect(await audio()).toEqual(quiet);
    await control("Cancel").click();

    await listen(track.getByRole("button", { name: "Play tuning", exact: true }), [40, 45, 50, 55, 59, 64]);
    const beforeDialog = await audio();
    await scoreOpener.click();
    await dialog.waitFor();
    await window.settle();
    expect(await audio()).toEqual({ ...beforeDialog, active: 0 });
    const dialogText = (await dialog.innerText()).replace(/\s+/gu, " ");
    expect(dialogText).toContain(standard);
    expect(dialogText).toMatch(/Library.{0,30}6 strings.{0,20}Guitar/u);
    expect(await preset.inputValue()).toBe("standard");

    const detail = control("Detail");
    expect(await detail.getAttribute("aria-expanded")).toBe("true");
    const rows = dialog.getByRole("textbox", { name: /^String [1-6] pitch$/u });
    expect(await rows.evaluateAll((inputs) => inputs.map((input) => input.getAttribute("aria-label")))).toEqual(
      [1, 2, 3, 4, 5, 6].map((string) => `String ${string} pitch`),
    );
    await detail.click();
    expect(await detail.getAttribute("aria-expanded")).toBe("false");
    expect(await rows.count()).toBe(0);
    await detail.click();
    expect(await detail.getAttribute("aria-expanded")).toBe("true");
    expect(await rows.count()).toBe(6);

    const footer = ["Keep the Fingering", "Cancel", "Adjust the Fingering"];
    const actions = dialog.getByRole("button", { name: /^(Keep the Fingering|Cancel|Adjust the Fingering)$/u });
    expect((await actions.allTextContents()).map((name) => name.trim())).toEqual(footer);
    const x = await Promise.all(footer.map(async (name) => (await control(name).boundingBox())?.x ?? NaN));
    expect(x[0]).toBeLessThan(x[1] ?? NaN);
    expect(x[1]).toBeLessThan(x[2] ?? NaN);

    await preset.selectOption({ label: "Drop D", value: "dropD" });
    expect(await pitch(6).inputValue()).toBe("D2");
    await listen(control("Play string 6"), [38]);

    // Hold the next resume so a natural end cannot account for the cleanup.
    await page.evaluate(() => {
      globalThis.window.tuningAudio.holdResume = true;
    });
    const beforeEdit = await audio();
    await control("Play string 6").click();
    expect(await page.evaluate(() => globalThis.window.tuningAudio.releaseResume !== null)).toBe(true);
    expect(await audio()).toEqual({ ...beforeEdit, active: 1 });
    await pitch(2).fill("A#3");
    await window.settle();
    expect(await audio()).toEqual({ ...beforeEdit, active: 0 });
    await page.evaluate(() => {
      const output = globalThis.window.tuningAudio;
      const resume = output.releaseResume;
      if (!resume) throw new Error("Missing the held resume.");
      output.holdResume = false;
      output.releaseResume = null;
      resume();
    });
    await window.settle();
    expect(await audio()).toEqual({ ...beforeEdit, active: 0 });

    expect(await preset.locator("option:checked").innerText()).toBe("Custom");
    await control("Flats").click();
    expect(await pitch(2).inputValue()).toBe("B♭3");
    await listen(control("Play string 2"), [58]);
    await control("Sharps").click();
    expect(await pitch(2).inputValue()).toBe("A♯3");
    await listen(control("Play string 2"), [58]);

    // A crossed tuning distinguishes the chosen string order from pitch sorting.
    await pitch(6).fill("G4");
    expect((await dialog.innerText()).replace(/\s+/gu, " ")).toContain("G4 A2 D3 G3 A♯3 E4");
    await listen(control("Play tuning"), [67, 45, 50, 55, 58, 64]);
    await control("Cancel").click();
    await window.settle();
    expect((await audio()).active).toBe(0);
    expect((await audio()).peak).toBe(1);
    expect(await window.text()).toBe(caret);
    expect((await opener.innerText()).replace(/\s+/gu, " ")).toContain(standard);
    expect(await scoreOpener.evaluate((element) => element === document.activeElement)).toBe(true);
    expect(calls).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("failed string audition reports unavailable audio alongside invalid pitch guidance", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    await page.evaluate(() => {
      Object.defineProperty(globalThis, "AudioContext", { value: undefined, configurable: true });
    });
    expect(await page.evaluate(() => typeof globalThis.AudioContext)).toBe("undefined");
    await window.choose("electricGuitar6");
    const caret = await window.text();
    const calls: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const call: string | undefined = request.postDataJSON()?.call;
      if (call === "submit" || call === "preview") calls.push(call);
    });

    const track = page.getByRole("tabpanel", { name: "Track", exact: true });
    const opener = track.getByRole("button", { name: "Edit tuning", exact: true });
    const summary = await opener.innerText();
    await opener.click();
    const dialog = page.getByRole("dialog", { name: "Tuning", exact: true });
    const invalidPitch = dialog.getByRole("textbox", { name: "String 1 pitch", exact: true });
    await invalidPitch.fill("H4");
    const alert = dialog.getByRole("alert");
    expect(await alert.innerText()).toContain("C-1 through G6");
    const play = dialog.getByRole("button", { name: "Play string 2", exact: true });
    expect(await play.isEnabled()).toBe(true);
    await play.click();
    await window.settle();

    const feedback = await alert.innerText();
    expect(feedback).toContain("C-1 through G6");
    expect(feedback, "A valid string can fail to play while another pitch is invalid").toContain(
      "Audio output is unavailable.",
    );
    expect(await invalidPitch.inputValue()).toBe("H4");
    expect(await dialog.getByRole("button", { name: "Keep the Fingering", exact: true }).isDisabled()).toBe(true);
    expect(await dialog.getByRole("button", { name: "Adjust the Fingering", exact: true }).isDisabled()).toBe(true);
    await window.press("Escape");
    expect(await dialog.count()).toBe(0);
    expect(await opener.innerText()).toBe(summary);
    expect(await window.text()).toBe(caret);
    expect(calls).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
