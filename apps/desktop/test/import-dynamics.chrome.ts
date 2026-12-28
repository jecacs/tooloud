import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Response } from "playwright-core";
import { expect, test } from "vitest";
import type { ImportAccepted, Intent, Page, ProjectResult } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

const fixture = new URL("../../../tests/fixtures/import/dynamics/explicit-levels.gp", import.meta.url);
const evidence = process.env.TOO_LOUD_IMPORT_EVIDENCE;

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const bar = (page: Page) => page.score.parts[0]?.staves[0]?.bars[0];

async function answer<T>(response: Response): Promise<T> {
  const payload = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in payload) throw new Error(payload.error.message);
  return payload.ok;
}

async function project(window: Window, action: string, activate: () => Promise<unknown>) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      const request = response.request().postDataJSON();
      return (
        new URL(response.url()).pathname === "/session" && request?.call === "project" && request.action === action
      );
    }),
    activate(),
  ]);
  const result = await answer<ProjectResult>(response);
  await window.settle();
  return result;
}

function music(page: Page) {
  const measure = bar(page);
  return {
    dynamics: measure?.dynamics,
    cells: measure?.voices[0]?.cells.map((cell) => {
      const written = { kind: cell.kind, onset: cell.onset, value: cell.value };
      return cell.kind === "notes"
        ? { ...written, notes: cell.notes.map(({ midi, written, stop }) => ({ midi, written, stop })) }
        : written;
    }),
  };
}

async function assertVisibleMarks(window: Window, snapshot: Page) {
  const marks = window.page.getByRole("list", { name: "Written dynamics in bar 1" }).getByRole("listitem");
  const glyph = (pattern: RegExp) => window.page.locator(".drawing svg text").filter({ hasText: pattern });
  expect(bar(snapshot)?.dynamics).toEqual([
    { level: "f", onset: "0", voice: null },
    { level: "p", onset: "1", voice: null },
    { level: "mf", onset: "2", voice: null },
  ]);
  expect(bar(snapshot)?.voices[0]?.cells.map(({ kind, onset }) => [kind, onset])).toEqual([
    ["notes", "0"],
    ["rest", "1"],
    ["notes", "2"],
    ["rest", "3"],
  ]);
  expect(await marks.count()).toBe(1);
  expect(await marks.first().textContent()).toContain("p · Staff · 1 quarter notes from start");
  expect(await button(window, "Remove p in bar 1, 1 quarter notes from start").isVisible()).toBe(true);
  expect(await glyph(/^\uE522$/).count()).toBe(1);
  expect(await glyph(/^\uE52D$/).count()).toBe(1);
  expect(await glyph(/^\uE520$/).count()).toBe(0);
}

test("shows the two attack glyphs and the written-rest level through linked edition and fresh reopen", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-gp7-levels-"));
  const oldLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  let desk: Desk | undefined;
  try {
    desk = await Desk.start();
    const window = await desk.open({ width: 1440, height: 1000 });
    const { page, shortcuts } = window;
    try {
      await page.getByRole("combobox", { name: "Open a score", exact: true }).waitFor();
      const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
      await chooser.setFiles({
        name: "explicit-levels.gp",
        mimeType: "application/zip",
        buffer: await readFile(fixture),
      });
      const review = page.getByRole("region", { name: "Review score import" });
      await review.getByText("explicit-levels.gp", { exact: true }).waitFor();
      expect(
        await review.getByText(/marks on written rests are available in the Written dynamics list/).isVisible(),
      ).toBe(true);
      const [approval] = await Promise.all([
        page.waitForResponse(
          (response) =>
            new URL(response.url()).pathname === "/session/import" &&
            response.request().postDataJSON()?.call === "importAccept",
        ),
        review.getByRole("button", { name: "Open imported score", exact: true }).click(),
      ]);
      const { page: initial } = await answer<ImportAccepted>(approval);
      if (!initial) throw new Error("Missing approved score.");
      await window.settle();
      await assertVisibleMarks(window, initial);
      if (evidence) await page.screenshot({ path: join(evidence, "gp7-dynamics-approved.png") });

      const selected = bar(initial)?.voices[0]?.cells[2];
      if (selected?.kind !== "notes" || !selected.notes[0]) throw new Error("Missing the later attack.");
      const note = selected.notes[0].note;
      const frets = (await window.frets()).filter(({ text }) => text === "0").sort((left, right) => left.x - right.x);
      const fret = frets.at(-1);
      const head = (await window.heads()).find((head) => fret && Math.abs(head.x - fret.x) < 3);
      if (!head || !fret) throw new Error("Missing the linked representations of the later attack.");
      await window.click(head);
      expect(await window.text()).toMatch(/^Bar 1, beat 3\b.*\bE5\b/);
      await window.click(fret);
      expect(await window.text()).toBe("Bar 1, beat 3, string 1: E5, sounds E4, string 1 fret 0, quarter");
      expect(await window.boxes("selection")).toHaveLength(2);

      const changes: Intent[] = [];
      page.on("request", (request) => {
        if (new URL(request.url()).pathname !== "/session") return;
        const call = request.postDataJSON();
        if (call.call === "submit") changes.push(call.intent);
      });
      const edited = await window.change("2", "Enter");
      expect(changes.map(({ action }) => action)).toEqual([
        { do: "edit", edits: [{ do: "changeFret", note, stop: { string: 1, fret: 2 } }] },
      ]);
      expect(bar(edited.page)?.voices[0]?.cells[2]).toMatchObject({
        event: selected.event,
        notes: [{ note, midi: 66, stop: { string: 1, fret: 2 } }],
      });
      await assertVisibleMarks(window, edited.page);
      const undone = await window.change(shortcuts.undo);
      expect(music(undone.page)).toEqual(music(initial));
      const redone = await window.change(shortcuts.redo);
      expect(music(redone.page)).toEqual(music(edited.page));

      const saved = await project(window, "save", () => button(window, "Save project").click());
      if (saved.kind !== "saved") throw new Error("Missing saved project.");
      await button(window, /^Project library, Project \d+ · Saved$/).click();
      await project(window, "closeProject", () => button(window, "Close project…").click());

      const reopened = await desk.open({ width: 1440, height: 1000 });
      try {
        await button(reopened, /^Project library,/).click();
        const restored = await project(reopened, "open", () =>
          button(reopened, `Open Project ${saved.project.id}`).click(),
        );
        if (restored.kind !== "opened") throw new Error("Missing reopened project.");
        expect(music(restored.page)).toEqual(music(edited.page));
        expect(restored.page.canUndo).toBe(false);
        expect(restored.page.canRedo).toBe(false);
        await assertVisibleMarks(reopened, restored.page);
        if (evidence) await reopened.page.screenshot({ path: join(evidence, "gp7-dynamics-reopened.png") });
        expect(reopened.complaints).toEqual([]);
      } finally {
        await reopened.page.close();
      }
      expect(window.complaints).toEqual([]);
    } finally {
      await page.close();
    }
  } finally {
    await desk?.end();
    if (oldLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = oldLibrary;
    await rm(library, { recursive: true, force: true });
  }
});
