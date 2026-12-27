import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Pitch } from "@too-loud/notation-adapter";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-tuning-group-"));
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

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const isFocused = (control: ReturnType<typeof button>) =>
  control.evaluate((element) => element === document.activeElement);

function tuningControls(window: Window) {
  const { page } = window;
  const track = page.getByRole("tabpanel", { name: "Track", exact: true });
  const dialog = page.getByRole("dialog", { name: "Tuning", exact: true });
  return {
    opener: track.getByRole("button", { name: "Edit tuning", exact: true }),
    dialog,
    action: (name: string) => dialog.getByRole("button", { name, exact: true }),
    field: (number: number) => dialog.getByRole("textbox", { name: `String ${number} pitch`, exact: true }),
    preset: dialog.getByRole("combobox", { name: "Tuning preset", exact: true }),
    summary: dialog.getByLabel("Open string pitches", { exact: true }),
  };
}

function watchSubmissions(window: Window) {
  const intents: Intent[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const body = request.postDataJSON();
    if (body?.call === "submit") intents.push(body.intent);
  });
  return intents;
}

test("lowering the standard six strings steps the entire tuning in the selected spelling", async () => {
  const window = await desk.open();
  const tune = tuningControls(window);
  try {
    await window.choose("electricGuitar6");
    const requests = watchSubmissions(window);
    await tune.opener.click();
    expect(await tune.summary.innerText()).toBe("E2 A2 D3 G3 B3 E4");
    const flats = tune.action("Flats");
    const sharps = tune.action("Sharps");
    expect(await flats.getAttribute("aria-pressed")).toBe("true");
    await sharps.click();
    const lower = tune.action("Lower all strings");
    expect(await lower.count(), "The Track tuning dialog must offer a group semitone step.").toBe(1);
    await lower.click();
    expect(await tune.summary.innerText()).toBe("D♯2 G♯2 C♯3 F♯3 A♯3 D♯4");

    const raise = tune.action("Raise all strings");
    await raise.click();
    expect(await tune.summary.innerText()).toBe("E2 A2 D3 G3 B3 E4");
    expect(await sharps.getAttribute("aria-pressed")).toBe("true");
    expect(await flats.getAttribute("aria-pressed")).toBe("false");
    await tune.action("Lower string 1").click();
    expect(await tune.field(1).inputValue()).toBe("D♯4");
    await tune.action("Raise string 1").click();
    expect(await tune.field(1).inputValue()).toBe("E4");

    await flats.click();
    await lower.click();
    expect(await tune.summary.innerText()).toBe("E♭2 A♭2 D♭3 G♭3 B♭3 E♭4");
    await raise.click();
    expect(await tune.summary.innerText()).toBe("E2 A2 D3 G3 B3 E4");
    expect(await flats.getAttribute("aria-pressed")).toBe("true");
    await tune.action("Raise string 1").click();
    await tune.action("Lower string 1").click();
    await tune.action("Lower string 1").click();
    expect(await tune.field(1).inputValue()).toBe("E♭4");

    await sharps.click();
    expect(await tune.summary.innerText()).toBe("E2 A2 D3 G3 B3 D♯4");
    await tune.preset.selectOption("dropD");
    expect(await tune.summary.innerText()).toBe("D2 A2 D3 G3 B3 E4");
    expect(await flats.getAttribute("aria-pressed")).toBe("true");
    await tune.field(2).fill("A#3");
    expect(await tune.field(2).inputValue()).toBe("A#3");
    expect(await tune.summary.innerText()).toBe("D2 A2 D3 G3 A♯3 E4");
    await flats.click();
    expect(await tune.summary.innerText()).toBe("D2 A2 D3 G3 B♭3 E4");

    const detail = tune.action("Detail");
    await detail.click();
    expect(await detail.getAttribute("aria-expanded")).toBe("false");
    expect(await lower.count()).toBe(0);
    expect(await raise.count()).toBe(0);
    expect(await tune.field(1).count()).toBe(0);
    expect(await tune.summary.innerText()).toBe("D2 A2 D3 G3 B♭3 E4");
    await detail.click();
    expect(await tune.field(2).inputValue()).toBe("B♭3");
    await tune.action("Cancel").click();
    await window.settle();
    expect(await tune.dialog.count()).toBe(0);
    expect(await tune.opener.innerText()).toContain("E2 A2 D3 G3 B3 E4");
    expect(await isFocused(tune.opener)).toBe(true);
    expect(requests).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("the 720 × 480 nine-string draft steps low octaves and keeps its footer reachable", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const tune = tuningControls(window);
  const pitches = () => Promise.all(Array.from({ length: 9 }, (_, i) => tune.field(i + 1).inputValue()));
  const standard = ["E4", "B3", "G3", "D3", "A2", "E2", "B1", "F♯1", "C♯1"];
  try {
    await window.choose("electricGuitar9");
    const requests = watchSubmissions(window);
    await button(window, "Edit tuning from score").click();
    expect(await tune.dialog.innerText()).toContain("24 frets");
    expect(await tune.action("Sharps").getAttribute("aria-pressed")).toBe("true");
    expect(await pitches()).toEqual(standard);

    const lower = tune.action("Lower all strings");
    const raise = tune.action("Raise all strings");
    const [left, right, pitch] = await Promise.all([
      lower.boundingBox(),
      raise.boundingBox(),
      tune.field(1).boundingBox(),
    ]);
    if (!left || !right || !pitch) throw new Error("Missing the group controls or first pitch.");
    expect(Math.abs(left.x - pitch.x)).toBeLessThan(1);
    expect(left.x + left.width).toBeLessThanOrEqual(right.x);
    expect(left.y + left.height).toBeLessThanOrEqual(pitch.y);

    await tune.action("Play tuning").focus();
    await window.press("Tab");
    expect(await isFocused(lower)).toBe(true);
    await window.press("Enter");
    expect(await pitches()).toEqual(["D♯4", "A♯3", "F♯3", "C♯3", "G♯2", "D♯2", "A♯1", "F1", "C1"]);
    await window.press("Enter");
    expect(await pitches()).toEqual(["D4", "A3", "F3", "C3", "G2", "D2", "A1", "E1", "B0"]);
    await window.press("Tab");
    expect(await isFocused(raise)).toBe(true);
    await window.press("Space", "Space", "Tab");
    expect(await pitches()).toEqual(standard);
    expect(await isFocused(tune.field(1))).toBe(true);

    await tune.action("Flats").click();
    await tune.field(1).fill("G6");
    expect(await lower.isEnabled()).toBe(true);
    expect(await raise.isDisabled()).toBe(true);
    await tune.field(9).fill("C-1");
    expect(await lower.isDisabled()).toBe(true);
    expect(await raise.isDisabled()).toBe(true);
    await tune.field(1).fill("H4");
    expect(await lower.isDisabled()).toBe(true);
    expect(await raise.isDisabled()).toBe(true);
    expect(await tune.action("Raise string 2").isEnabled()).toBe(true);
    expect(await tune.field(9).inputValue()).toBe("C-1");
    expect(await tune.preset.inputValue()).toBe("custom");
    await tune.preset.selectOption("standard");
    expect(await pitches()).toEqual(standard);
    expect(await tune.action("Sharps").getAttribute("aria-pressed")).toBe("true");

    await tune.field(6).fill("A#2");
    await tune.action("Flats").click();
    // String 9 crosses string 8 and duplicates string 5.
    await tune.field(9).fill("A2");
    await lower.click();
    expect(await pitches()).toEqual(["E♭4", "B♭3", "G♭3", "D♭3", "A♭2", "A2", "B♭1", "F1", "A♭2"]);
    expect(await tune.summary.innerText()).toBe("A♭2 F1 B♭1 A2 A♭2 D♭3 G♭3 B♭3 E♭4");
    const cancel = tune.action("Cancel");
    const footer = await cancel.boundingBox();
    if (!footer) throw new Error("Missing the compact footer.");
    expect(footer.x).toBeGreaterThanOrEqual(0);
    expect(footer.x + footer.width).toBeLessThanOrEqual(720);
    expect(footer.y).toBeGreaterThanOrEqual(0);
    expect(footer.y + footer.height).toBeLessThanOrEqual(480);
    const lastPitch = tune.field(9);
    await lastPitch.focus();
    expect(
      await lastPitch.evaluate((field) => {
        const { x, y, width, height } = field.getBoundingClientRect();
        return document.elementFromPoint(x + width / 2, y + height / 2) === field;
      }),
    ).toBe(true);
    expect(await cancel.boundingBox()).toEqual(footer);
    for (let count = 0; count < 10 && !(await isFocused(cancel)); count++) await window.press("Tab");
    expect(await isFocused(cancel)).toBe(true);
    await window.press("Enter");
    expect(await tune.dialog.count()).toBe(0);
    expect(requests).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

function firstNote(page: Page) {
  const cell = page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
  if (cell?.kind !== "notes" || !cell.notes[0]) throw new Error("Missing the original quarter note.");
  return cell.notes[0];
}

function tuningOf(page: Page) {
  const guitar = page.score.parts[0]?.instrument;
  if (guitar?.kind !== "fretted") throw new Error("Missing the electric guitar.");
  return guitar.strings.map(({ open }) => open);
}

async function clickFor<T>(
  window: Window,
  control: ReturnType<typeof button>,
  call: "submit" | "project",
  action?: string,
) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === call && (action === undefined || request.action === action);
    }),
    control.click(),
  ]);
  const answer = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in answer) throw new Error(answer.error.message);
  await window.settle();
  return answer.ok;
}

test("Keep commits one undoable group move that survives Save, and Adjust preserves the sounding note", async () => {
  const window = await desk.open();
  const tune = tuningControls(window);
  const pitch = (step: Pitch["step"], octave: number, alteration = 0): Pitch => ({ step, alteration, octave });
  const lowered = [
    pitch("D", 4, 1),
    pitch("A", 3, 1),
    pitch("F", 3, 1),
    pitch("C", 3, 1),
    pitch("G", 2, 1),
    pitch("D", 2, 1),
  ];
  try {
    await window.choose("electricGuitar6");
    const { page } = window;
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    await page.getByRole("tab", { name: "Electric 6", exact: true, selected: true }).waitFor();
    await expect.poll(() => window.hasFocus()).toBe(true);
    await sheet.locator(".caret").waitFor({ state: "visible" });
    await expect.poll(() => window.caretInSight()).toBe(true);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, string 1:/);
    await window.press(...Array(5).fill("ArrowDown"));
    expect(await window.text()).toMatch(/^Bar 1, beat 1, string 6:/);
    const before = (await window.change("0")).page;
    const cell = before.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
    expect(cell?.kind).toBe("notes");
    if (cell?.kind !== "notes") throw new Error("Missing the first written attack.");
    expect(cell.notes).toHaveLength(1);
    const original = firstNote(before);
    expect(original).toMatchObject({ midi: 40, stop: { string: 6, fret: 0 } });
    const requests = watchSubmissions(window);
    await tune.opener.click();
    await tune.action("Sharps").click();
    await tune.action("Lower all strings").click();
    await window.settle();
    expect(requests).toEqual([]);

    const kept = await clickFor<Submitted>(window, tune.action("Keep the Fingering"), "submit");
    expect(requests).toHaveLength(1);
    expect(requests[0]).toMatchObject({ session: before.score.session, expected: before.score.revision });
    expect(requests[0]?.action).toEqual({
      do: "edit",
      edits: [
        { do: "retuneElectric", part: before.score.parts[0]?.part, tuning: lowered, preserve: "frets", choices: [] },
      ],
    });
    expect(kept.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(kept.page.score.revision).toBe(String(BigInt(before.score.revision) + 1n));
    expect(tuningOf(kept.page)).toEqual(lowered);
    expect(firstNote(kept.page)).toMatchObject({ note: original.note, midi: 39, stop: { string: 6, fret: 0 } });

    const undone = await clickFor<Submitted>(window, button(window, "Undo"), "submit");
    expect(undone.reply).toMatchObject({ result: "done", change: { kind: "undone" } });
    expect(tuningOf(undone.page)).toEqual(tuningOf(before));
    expect(firstNote(undone.page)).toEqual(original);
    const redone = await clickFor<Submitted>(window, button(window, "Redo"), "submit");
    expect(redone.reply).toMatchObject({ result: "done", change: { kind: "redone" } });
    expect(tuningOf(redone.page)).toEqual(lowered);
    expect(firstNote(redone.page)).toEqual(firstNote(kept.page));

    const saved = await clickFor<ProjectResult>(window, button(window, "Save project"), "project", "save");
    if (saved.kind !== "saved") throw new Error("Missing the saved project.");
    const id = saved.project.id;
    await button(window, `Project library, Project ${id} · Saved`).click();
    await clickFor<ProjectResult>(window, button(window, "Close project…"), "project", "closeProject");

    const fresh = await desk.open();
    try {
      await button(fresh, /^Project library, Unsaved score/).click();
      const reopened = await clickFor<ProjectResult>(fresh, button(fresh, `Open Project ${id}`), "project", "open");
      if (reopened.kind !== "opened") throw new Error("Missing the reopened project.");
      expect(reopened.page.score.session).not.toBe(before.score.session);
      expect(tuningOf(reopened.page)).toEqual(lowered);
      const { midi, stop, sounding, written } = firstNote(kept.page);
      expect(firstNote(reopened.page)).toMatchObject({ midi, stop, sounding, written });

      const reopenedTune = tuningControls(fresh);
      await reopenedTune.opener.click();
      expect(await reopenedTune.summary.innerText()).toBe("D♯2 G♯2 C♯3 F♯3 A♯3 D♯4");
      expect(await reopenedTune.action("Sharps").getAttribute("aria-pressed")).toBe("true");
      const adjust = reopenedTune.action("Adjust the Fingering");
      await reopenedTune.action("Raise all strings").click();
      const refused = await clickFor<Submitted>(fresh, adjust, "submit");
      expect(refused.reply).toMatchObject({ result: "refused" });
      expect(refused.page.score).toEqual(reopened.page.score);
      expect(await adjust.isDisabled()).toBe(true);
      await reopenedTune.action("Lower all strings").click();
      await reopenedTune.action("Lower all strings").click();
      const adjusted = await clickFor<Submitted>(fresh, adjust, "submit");
      expect(adjusted.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
      expect(firstNote(adjusted.page)).toEqual({ ...firstNote(reopened.page), stop: { string: 6, fret: 1 } });
      expect(await reopenedTune.dialog.count()).toBe(0);
      expect(fresh.complaints).toEqual([]);
    } finally {
      await fresh.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("an uncertain group edit locks both arrows until Check edit result resolves the same operation", async () => {
  const window = await desk.open();
  const tune = tuningControls(window);
  try {
    await window.choose("electricGuitar6");
    const requests = watchSubmissions(window);
    let loseResult = true;
    await window.page.route("**/session", async (route) => {
      if (loseResult && route.request().postDataJSON()?.call === "submit") {
        await route.fulfill({ status: 200, json: { ok: null } });
        return;
      }
      await route.continue();
    });

    await tune.opener.click();
    const lower = tune.action("Lower all strings");
    const raise = tune.action("Raise all strings");
    await lower.click();
    await tune.action("Keep the Fingering").click();
    const check = tune.action("Check edit result");
    await check.waitFor();
    expect(await lower.isDisabled()).toBe(true);
    expect(await raise.isDisabled()).toBe(true);
    expect(await tune.action("Sharps").isDisabled()).toBe(true);
    expect(await tune.summary.innerText()).toBe("E♭2 A♭2 D♭3 G♭3 B♭3 E♭4");
    expect(requests.length).toBeGreaterThan(0);
    const original = requests[0];

    loseResult = false;
    const resolved = await clickFor<Submitted>(window, check, "submit");
    expect(resolved.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(requests.length).toBeGreaterThan(1);
    for (const request of requests) expect(request).toEqual(original);
    expect(await tune.dialog.count()).toBe(0);
    expect(await tune.opener.innerText()).toContain("E♭2 A♭2 D♭3 G♭3 B♭3 E♭4");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
