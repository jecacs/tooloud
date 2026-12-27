import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportAccepted, Intent, Page, ProjectResult } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-import-voices-"));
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

const fixture = new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url);

async function source() {
  const seed = await readFile(fixture, "utf8");
  const second =
    "<backup><duration>4</duration></backup>" +
    "<note><pitch><step>B</step><octave>4</octave></pitch><duration>1</duration><voice>4</voice><type>quarter</type>" +
    "<notations><technical><string>2</string><fret>0</fret></technical></notations></note>" +
    "<note><rest/><duration>1</duration><voice>4</voice><type>quarter</type></note>".repeat(3);
  return Buffer.from(seed.replace("</measure>", `${second}</measure>`));
}

async function answer<T>(response: Response): Promise<T> {
  const payload = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in payload) throw new Error(payload.error.message);
  return payload.ok;
}

async function project(window: Window, action: string, run: () => Promise<unknown>) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      const request = response.request().postDataJSON();
      return (
        new URL(response.url()).pathname === "/session" && request?.call === "project" && request.action === action
      );
    }),
    run(),
  ]);
  const result = await answer<ProjectResult>(response);
  await window.settle();
  return result;
}

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const voice = (window: Window, slot: number) => button(window, `Voice ${slot}`);
const bar = (page: Page) => page.score.parts[0]?.staves[0]?.bars[0]?.voices ?? [];
const music = (page: Page) =>
  bar(page).map(({ voice, cells }) => ({
    voice,
    cells: cells.map(({ kind, onset, value, ...cell }) => ({
      kind,
      onset,
      value,
      notes: "notes" in cell ? cell.notes.map(({ midi, stop, written }) => ({ midi, stop, written })) : [],
    })),
  }));

async function selectVoiceFour(window: Window) {
  expect(await voice(window, 4).textContent()).toBe("4");
  await voice(window, 4).press("Space");
  await window.settle();
  expect(await voice(window, 4).getAttribute("aria-current")).toBe("true");
}

test("opens sparse MusicXML voices and edits the same voice 4 note through linked staff and TAB", async () => {
  const window = await desk.open({ width: 1440, height: 1000 });
  const { page, shortcuts } = window;
  const name = "numbered-voices.musicxml";
  try {
    const review = page.getByRole("region", { name: "Review score import" });
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
    await chooser.setFiles({ name, mimeType: "application/xml", buffer: await source() });
    await review.getByText(name, { exact: true }).waitFor();
    await window.settle();
    const approve = review.getByRole("button", { name: "Open imported score", exact: true });
    expect(await approve.count(), (await review.innerText()).trim()).toBe(1);
    const [approval] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session/import" &&
          response.request().postDataJSON()?.call === "importAccept",
      ),
      approve.click(),
    ]);
    const { page: initial } = await answer<ImportAccepted>(approval);
    if (!initial) throw new Error("Missing the approved score.");
    await window.settle();
    expect(initial.canUndo).toBe(false);
    expect(initial.canRedo).toBe(false);
    expect(bar(initial).map(({ voice }) => voice)).toEqual([1, 4]);
    const attack = bar(initial)[1]?.cells[0];
    if (attack?.kind !== "notes") throw new Error("Missing the initial voice 4 attack.");
    expect(attack.notes).toHaveLength(1);
    const selected = attack.notes[0];
    if (!selected) throw new Error("Missing the initial voice 4 tone.");
    expect(selected).toMatchObject({ midi: 59, stop: { string: 2, fret: 0 } });

    const edits: Intent[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const call = request.postDataJSON();
      if (call.call === "submit") edits.push(call.intent);
    });
    await selectVoiceFour(window);
    expect(await voice(window, 2).textContent()).toBe("2+");
    expect(await voice(window, 3).textContent()).toBe("3+");
    const heads = (await window.heads()).sort((a, b) => a.y - b.y);
    const zeros = (await window.frets()).filter(({ text }) => text === "0").sort((a, b) => a.y - b.y);
    expect(heads).toHaveLength(2);
    expect(zeros).toHaveLength(2);
    await window.click(heads[1]);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, at B4: B4, sounds B3, string 2 fret 0/);
    await window.click(zeros[1]);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, string 2: B4, sounds B3, string 2 fret 0/);
    expect(edits).toEqual([]);

    const edited = await window.change("2", "Enter");
    expect(edits).toHaveLength(1);
    expect(edits[0]?.action).toEqual({
      do: "edit",
      edits: [{ do: "changeFret", note: selected.note, stop: { string: 2, fret: 2 } }],
    });
    expect(edited.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(edited.page.score.revision).toBe("1");
    expect(bar(edited.page)[0]).toEqual(bar(initial)[0]);
    expect(bar(edited.page)[1]?.cells.slice(1)).toEqual(bar(initial)[1]?.cells.slice(1));
    expect(bar(edited.page)[1]?.cells[0]).toMatchObject({
      event: attack.event,
      notes: [{ note: selected.note, midi: 61, stop: { string: 2, fret: 2 } }],
    });
    await window.click(await window.headOf("2"));
    expect(await window.text()).toMatch(/^Bar 1, beat 1, at C♯5: C♯5, sounds C♯4, string 2 fret 2/);

    const undone = await window.change(shortcuts.undo);
    expect(undone.page.canUndo).toBe(false);
    expect(bar(undone.page)).toEqual(bar(initial));
    const redone = await window.change(shortcuts.redo);
    expect(redone.page.canRedo).toBe(false);
    expect(bar(redone.page)).toEqual(bar(edited.page));

    const saved = await project(window, "save", () => button(window, "Save project").click());
    if (saved.kind !== "saved") throw new Error("Missing the saved numbered voices.");
    await button(window, /^Project library, Project \d+ · Saved$/).click();
    await project(window, "closeProject", () => button(window, "Close project…").click());

    const reopened = await desk.open({ width: 1440, height: 1000 });
    try {
      await button(reopened, /^Project library,/).click();
      const stored = await project(reopened, "open", () =>
        button(reopened, `Open Project ${saved.project.id}`).click(),
      );
      if (stored.kind !== "opened") throw new Error("The numbered voices did not reopen.");
      expect(stored.page.score.session).not.toBe(initial.score.session);
      expect(stored.page.canUndo).toBe(false);
      expect(stored.page.canRedo).toBe(false);
      expect(music(stored.page)).toEqual(music(edited.page));
      await selectVoiceFour(reopened);
      await reopened.click(await reopened.headOf("2"));
      expect(await reopened.text()).toMatch(/^Bar 1, beat 1, at C♯5: C♯5, sounds C♯4, string 2 fret 2/);
      expect(reopened.complaints).toEqual([]);
    } finally {
      await reopened.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
