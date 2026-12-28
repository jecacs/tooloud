import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Response } from "playwright-core";
import { expect, test } from "vitest";
import type { ImportAccepted, Intent, Page, ProjectResult } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

const fixture = new URL("../../../tests/fixtures/import/paired/two-voices.gp", import.meta.url);

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const bar = (page: Page, measure = 0) => page.score.parts[0]?.staves[0]?.bars[measure];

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

function writtenMusic(page: Page) {
  return page.score.parts.map((part) =>
    part.staves.map((staff) =>
      staff.bars.map(({ voices, dynamics }) => ({
        dynamics,
        voices: voices.map(({ voice, cells }) => ({
          voice,
          cells: cells.map((cell) =>
            cell.kind === "notes"
              ? {
                  kind: cell.kind,
                  onset: cell.onset,
                  value: cell.value,
                  notes: cell.notes.map(({ midi, written, stop }) => ({ midi, written, stop })),
                }
              : cell,
          ),
        })),
      })),
    ),
  );
}

async function assertDynamicInk(window: Window) {
  const marks = window.page.locator(".drawing svg text").filter({ hasText: String.fromCodePoint(0xe52d) });
  await expect.poll(() => marks.count()).toBe(26);
  await window.page.evaluate(() => document.fonts.ready);
  const measured = await marks.evaluateAll((glyphs) => {
    const canvas = document.createElement("canvas").getContext("2d");
    if (!canvas) throw new Error("Missing font measurement context.");
    const boxes = glyphs.map((glyph) => {
      if (!(glyph instanceof SVGTextElement)) throw new Error("Expected an SVG dynamic.");
      const transform = glyph.getScreenCTM();
      if (!transform) throw new Error("Missing mounted notation transform.");
      const at = glyph.getStartPositionOfChar(0).matrixTransform(transform);
      const style = getComputedStyle(glyph);
      canvas.font = `${style.fontSize} ${style.fontFamily}`;
      const ink = canvas.measureText(glyph.textContent ?? "");
      return {
        family: style.fontFamily,
        x: at.x,
        top: at.y - ink.actualBoundingBoxAscent * transform.d,
        bottom: at.y + ink.actualBoundingBoxDescent * transform.d,
        left: at.x - ink.actualBoundingBoxLeft * transform.a,
        right: at.x + ink.actualBoundingBoxRight * transform.a,
      };
    });
    let coincident = 0;
    let collisions = 0;
    let minimumVerticalGap = Number.POSITIVE_INFINITY;
    for (const [index, a] of boxes.entries()) {
      for (const b of boxes.slice(index + 1)) {
        if (Math.abs(a.x - b.x) > 0.1) continue;
        coincident++;
        const gap = Math.max(a.top, b.top) - Math.min(a.bottom, b.bottom);
        if (gap < 0 && Math.max(a.left, b.left) < Math.min(a.right, b.right)) collisions++;
        minimumVerticalGap = Math.min(minimumVerticalGap, gap);
      }
    }
    return {
      coincident,
      collisions,
      minimumVerticalGap,
      measuredBravura: boxes.every((box) => box.family.includes("Bravura") && box.bottom > box.top),
    };
  });
  expect(measured).toMatchObject({ coincident: 8, collisions: 0, measuredBravura: true });
  expect(measured.minimumVerticalGap).toBeGreaterThan(0);
}

test("opens both complete GP8 voices and edits the same second-voice attack through linked staff and TAB", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-import-paired-"));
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
      await chooser.setFiles({ name: "two-voices.gp", mimeType: "application/zip", buffer: await readFile(fixture) });
      const review = page.getByRole("region", { name: "Review score import" });
      await review.getByText("two-voices.gp", { exact: true }).waitFor();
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
      expect(bar(initial)?.voices.map(({ voice }) => voice)).toEqual([1, 2]);
      expect(bar(initial, 1)?.voices.map(({ voice }) => voice)).toEqual([1, 2]);
      await assertDynamicInk(window);

      const selected = bar(initial)?.voices[1]?.cells[1];
      if (selected?.kind !== "notes" || !selected.notes[0]) throw new Error("Missing the second-voice attack.");
      expect(selected.onset).toBe("3/4");
      const note = selected.notes[0].note;
      const voice = button(window, "Voice 2");
      await voice.press("Space");
      await window.settle();
      expect(await voice.getAttribute("aria-current")).toBe("true");
      const changes: Intent[] = [];
      page.on("request", (request) => {
        if (new URL(request.url()).pathname !== "/session") return;
        const call = request.postDataJSON();
        if (call.call === "submit") changes.push(call.intent);
      });

      // The independent 3/4 onset has exactly one notehead on its column.
      const heads = await window.heads();
      const matches = (x: number) => heads.filter((head) => Math.abs(head.x - x) < 3);
      const fret = (await window.frets())
        .filter(({ text, x }) => text === "3" && matches(x).length === 1)
        .sort((left, right) => left.y - right.y || left.x - right.x)[0];
      if (!fret) throw new Error("Missing independently timed fret.");
      await window.click(matches(fret.x)[0]);
      expect(await window.text()).toMatch(/Bar 1.*D5/);
      await window.click(fret);
      expect(await window.text()).toMatch(/Bar 1.*string 2.*D5/);
      expect(changes).toEqual([]);

      const edited = await window.change("4", "Enter");
      expect(changes.map(({ action }) => action)).toEqual([
        { do: "edit", edits: [{ do: "changeFret", note, stop: { string: 2, fret: 4 } }] },
      ]);
      expect(bar(edited.page)?.voices[0]).toEqual(bar(initial)?.voices[0]);
      expect(bar(edited.page)?.voices[1]?.cells[1]).toMatchObject({
        event: selected.event,
        notes: [{ note, midi: 63, stop: { string: 2, fret: 4 } }],
      });
      const undone = await window.change(shortcuts.undo);
      expect(writtenMusic(undone.page)).toEqual(writtenMusic(initial));
      expect(undone.page.canUndo).toBe(false);
      const redone = await window.change(shortcuts.redo);
      expect(writtenMusic(redone.page)).toEqual(writtenMusic(edited.page));
      expect(redone.page.canRedo).toBe(false);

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
        expect(writtenMusic(restored.page)).toEqual(writtenMusic(edited.page));
        expect(restored.page.canUndo).toBe(false);
        expect(restored.page.canRedo).toBe(false);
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
    await rm(library, { force: true, recursive: true });
  }
});
