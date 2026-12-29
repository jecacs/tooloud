import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportAccepted, Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const oldLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-import-vibrato-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  desk = await Desk.start();
});

afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (oldLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = oldLibrary;
    if (library) await rm(library, { recursive: true, force: true });
  }
});

const fixtures = new URL("../../../tests/fixtures/import/vibrato/", import.meta.url);
const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const barSlight = "Slight tremolo-bar vibrato";
const barWide = "Wide tremolo-bar vibrato";
const noteSlight = "Slight vibrato";
const noteWide = "Wide vibrato";

async function reply<T>(window: Window, path: string, call: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== path) return false;
      const request = response.request().postDataJSON();
      return request?.call === call && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  await window.settle();
  return result.ok;
}

async function change(window: Window, label: string) {
  const changed = await reply<Submitted>(window, "/session", "submit", () => button(window, label).click());
  expect(changed.reply.result).toBe("done");
  return changed.page;
}

function bars(page: Page) {
  return page.score.parts[0]?.staves[0]?.bars ?? [];
}

function cells(page: Page) {
  return bars(page).flatMap((bar) => bar.voices[0]?.cells ?? []);
}

function music(page: Page) {
  return bars(page).map((bar) => ({
    dynamics: bar.dynamics,
    cells: bar.voices[0]?.cells.map((cell) => {
      const written = { kind: cell.kind, onset: cell.onset, value: cell.value };
      if (cell.kind !== "notes") return written;
      return {
        ...written,
        tremoloBarVibrato: cell.tremoloBarVibrato,
        notes: cell.notes.map(({ midi, written, stop, vibrato, palmMute, articulation }) => ({
          midi,
          written,
          stop,
          vibrato,
          palmMute,
          articulation,
        })),
      };
    }),
  }));
}

async function markCounts(window: Window, expected: [number, number, number, number]) {
  const glyphs = [/^\uEAB2+$/u, /^\uEAB3+$/u, /^\uEABA+$/u, /^\uEABB+$/u];
  const count = (glyph: RegExp) => window.page.locator(".drawing svg text").filter({ hasText: glyph }).count();
  await expect.poll(() => Promise.all(glyphs.map(count))).toEqual(expected);
}

async function openingHighString(window: Window, staff: boolean) {
  const frets = (await window.frets()).filter(({ text }) => text === "0").sort((a, b) => a.x - b.x || a.y - b.y);
  const fret = frets[0];
  const head = (await window.heads()).filter(({ x }) => fret && Math.abs(x - fret.x) < 3).sort((a, b) => a.y - b.y)[0];
  if (!fret || !head) throw new Error("Missing linked staff and TAB for the opening chord.");
  await window.click(staff ? head : fret);
  const caret = staff ? "at E5" : "string 1";
  expect(await window.text()).toMatch(new RegExp(`^Bar 1, beat 1, ${caret}: E5.*string 1 fret 0`));
  expect(await window.boxes("selection")).toHaveLength(2);
}

test.each([
  ["compound-reversed.gp", "application/zip", { palmMute: true }],
  ["compound-reversed-bcfs.gpx", "application/octet-stream", { articulation: "dead" }],
  ["compound-reversed-bcfz.gpx", "application/octet-stream", { articulation: "dead" }],
] as const)("edits and restores separate imported note and event widths in %s", async (name, mimeType, companion) => {
  const window = await desk.open({ width: 1440, height: 1000 });
  const { page, shortcuts } = window;
  try {
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
    await chooser.setFiles({ name, mimeType, buffer: await readFile(new URL(name, fixtures)) });
    const review = page.getByRole("region", { name: "Review score import" });
    await review.getByText(name, { exact: true }).waitFor();
    expect(await review.getByText(/modulates preview pitch on sounding tones/i).isVisible()).toBe(true);
    const imported = await reply<ImportAccepted>(window, "/session/import", "importAccept", () =>
      review.getByRole("button", { name: "Open imported score", exact: true }).click(),
    );
    const initial = imported.page;
    if (!initial) throw new Error("Missing imported page.");
    expect(initial.canUndo).toBe(false);
    expect(initial.canRedo).toBe(false);
    expect(initial.score.measures[0]?.meter).toEqual({ beats: 12, unit: 8 });
    expect(
      bars(initial).map((bar) =>
        bar.voices[0]?.cells.map(({ kind, onset, value }) => [kind, onset, value.base, value.dots]),
      ),
    ).toEqual([
      [
        ["notes", "0", "quarter", 1],
        ["rest", "3/2", "quarter", 1],
        ["notes", "3", "quarter", 1],
        ["notes", "9/2", "quarter", 1],
      ],
      [
        ["notes", "0", "quarter", 1],
        ["rest", "3/2", "quarter", 1],
        ["notes", "3", "quarter", 1],
        ["rest", "9/2", "quarter", 1],
      ],
    ]);
    const [first, , repeated, , later] = cells(initial);
    if (first?.kind !== "notes" || repeated?.kind !== "notes" || later?.kind !== "notes") {
      throw new Error("Missing the opening chord or one of its reused occurrences.");
    }
    const tone = first.notes.find(({ stop }) => stop?.string === 1);
    if (!tone) throw new Error("Missing marked open E.");
    expect(tone.vibrato).toBe("slight");
    expect(first.tremoloBarVibrato).toBe("wide");
    expect(first.notes.find(({ stop }) => stop?.string === 6)).toMatchObject(companion);
    expect(repeated.event).not.toBe(first.event);
    expect(repeated.notes.find(({ stop }) => stop?.string === 1)?.note).not.toBe(tone.note);
    expect(later.notes[0]?.note).not.toBe(tone.note);
    await markCounts(window, [6, 2, 2, 4]);

    const edits: Intent["action"][] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const call = request.postDataJSON();
      if (call.call === "submit") edits.push(call.intent.action);
    });
    await openingHighString(window, true);
    expect(await button(window, noteSlight).getAttribute("aria-pressed")).toBe("true");
    const wider = await change(window, noteWide);
    expect(cells(wider)).toEqual([
      { ...first, notes: first.notes.map((note) => (note.note === tone.note ? { ...note, vibrato: "wide" } : note)) },
      ...cells(initial).slice(1),
    ]);
    await markCounts(window, [4, 4, 2, 4]);

    await openingHighString(window, false);
    expect(await button(window, barWide).getAttribute("aria-pressed")).toBe("true");
    const edited = await change(window, barSlight);
    const widerCells = cells(wider);
    expect(cells(edited)).toEqual([{ ...widerCells[0], tremoloBarVibrato: "slight" }, ...widerCells.slice(1)]);
    expect(edits).toEqual([
      { do: "edit", edits: [{ do: "setVibrato", note: tone.note, vibrato: "wide" }] },
      { do: "edit", edits: [{ do: "setTremoloBarVibrato", event: first.event, vibrato: "slight" }] },
    ]);
    await markCounts(window, [4, 4, 4, 2]);
    for (const [key, wanted] of [
      [shortcuts.undo, wider],
      [shortcuts.undo, initial],
      [shortcuts.redo, wider],
      [shortcuts.redo, edited],
    ] as const) {
      expect(cells((await window.change(key)).page)).toEqual(cells(wanted));
    }

    const saved = await reply<ProjectResult>(
      window,
      "/session",
      "project",
      () => button(window, "Save project").click(),
      "save",
    );
    if (saved.kind !== "saved") throw new Error("Missing saved project.");
    await button(window, /^Project library, Project \d+ · Saved$/).click();
    await reply<ProjectResult>(
      window,
      "/session",
      "project",
      () => button(window, "Close project…").click(),
      "closeProject",
    );

    const reopened = await desk.open({ width: 1440, height: 1000 });
    try {
      await button(reopened, /^Project library,/).click();
      const restored = await reply<ProjectResult>(
        reopened,
        "/session",
        "project",
        () => button(reopened, `Open Project ${saved.project.id}`).click(),
        "open",
      );
      if (restored.kind !== "opened") throw new Error("Missing reopened project.");
      expect(restored.page.score.session).not.toBe(initial.score.session);
      expect(restored.page.canUndo).toBe(false);
      expect(restored.page.canRedo).toBe(false);
      expect(restored.page.score.measures[0]?.meter).toEqual({ beats: 12, unit: 8 });
      expect(music(restored.page)).toEqual(music(edited));
      await markCounts(reopened, [4, 4, 4, 2]);
      await openingHighString(reopened, false);
      expect(await button(reopened, noteWide).getAttribute("aria-pressed")).toBe("true");
      expect(await button(reopened, barSlight).getAttribute("aria-pressed")).toBe("true");
      expect(reopened.complaints).toEqual([]);
    } finally {
      await reopened.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
