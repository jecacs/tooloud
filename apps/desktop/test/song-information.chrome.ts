import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-song-information-"));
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

const credits = { title: "Glass & <Aster>", artist: "Nera Vale", author: "Ivo Marsh" };
const empty = { title: "", artist: "", author: "" };

test("song information is one edit and preserves the second guitar's selected beat through history", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page, shortcuts } = window;
  try {
    await window.choose("guitarDuo");
    await page.getByRole("button", { name: "Go to track 2 bar 1", exact: true }).click();
    await window.settle();
    await window.click((await window.frets())[1]);
    const caret = await window.text();
    expect(caret).toContain("beat 2");
    expect(caret).toContain("string 1 fret 0");
    const song = page.getByRole("complementary", { name: "Inspector" }).getByRole("tab", { name: "Song", exact: true });
    const panel = page.getByRole("tabpanel", { name: "Song", exact: true });
    const edit = panel.getByRole("button", { name: "Edit song information" });
    const dialog = page.getByRole("dialog", { name: "Edit song information" });
    const title = dialog.getByRole("textbox", { name: "Title", exact: true });
    const tab = page.getByRole("tablist", { name: "Open scores", exact: true }).getByRole("tab", { selected: true });
    const heading = page.locator(".sheet .score-heading");

    await song.click();
    expect(await edit.count()).toBe(1);
    let submits = 0;
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") submits++;
    });

    await edit.click();
    await title.fill("Discarded title");
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    expect(await dialog.count()).toBe(0);
    expect(await tab.getAttribute("title")).toBe("Guitar duo");
    expect(await heading.locator(".score-heading-credits").count()).toBe(0);
    expect(await window.hasFocus()).toBe(true);
    expect(submits).toBe(0);

    await edit.click();
    expect(await title.inputValue()).toBe("");
    await title.fill(credits.title);
    await dialog.getByRole("textbox", { name: "Artist", exact: true }).fill(credits.artist);
    await dialog.getByRole("textbox", { name: "Music by", exact: true }).fill(credits.author);
    expect(await tab.getAttribute("title")).toBe("Guitar duo");
    expect(await heading.locator(".score-heading-credits").count()).toBe(0);
    const { response, value: applied } = await call<Submitted>(window, "submit", () =>
      dialog.getByRole("button", { name: "Apply", exact: true }).click(),
    );
    expect(applied).toMatchObject({ page: { songMetadata: credits }, reply: { change: { kind: "edited" } } });
    expect(response.request().postDataJSON().intent.action).toEqual({
      do: "edit",
      edits: [{ do: "setSongMetadata", ...credits }],
    });
    expect(await dialog.count()).toBe(0);
    expect(await tab.getAttribute("title")).toBe(credits.title);
    expect(await heading.locator("h1").textContent()).toBe(credits.title);
    expect(await heading.locator(".score-heading-artist").textContent()).toBe(credits.artist);
    expect(await heading.locator(".score-heading-author").textContent()).toBe(`Music by ${credits.author}`);
    for (const value of Object.values(credits)) expect(await panel.getByText(value, { exact: true }).count()).toBe(1);
    expect(await window.text()).toBe(caret);
    expect(await window.hasFocus()).toBe(true);
    expect(submits).toBe(1);

    const undo = await window.change(shortcuts.undo);
    expect(undo.page).toMatchObject({ songMetadata: empty, staff: applied.page.staff, voice: applied.page.voice });
    expect(undo.page.score.parts).toEqual(applied.page.score.parts);
    expect(await window.text()).toBe(caret);
    expect(await tab.getAttribute("title")).toBe("Guitar duo");
    expect(await heading.locator(".score-heading-credits").count()).toBe(0);
    const redo = await window.change(shortcuts.redo);
    expect(redo.page).toMatchObject({ songMetadata: credits, staff: applied.page.staff, voice: applied.page.voice });
    expect(redo.page.score.parts).toEqual(applied.page.score.parts);
    expect(await window.text()).toBe(caret);
    expect(await tab.getAttribute("title")).toBe(credits.title);
    expect(await heading.locator("h1").textContent()).toBe(credits.title);
    expect(await heading.locator(".score-heading-artist").textContent()).toBe(credits.artist);
    expect(await heading.locator(".score-heading-author").textContent()).toBe(`Music by ${credits.author}`);

    await window.press("1");
    await song.click();
    expect(await edit.isDisabled()).toBe(true);
    expect(await dialog.count()).toBe(0);
    expect(submits).toBe(3);
  } finally {
    await page.close();
  }
});

async function call<T>(window: Window, name: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === name && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  const body = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in body) throw new Error(body.error.message);
  await window.settle();
  return { response, value: body.ok };
}

test("a compact draft isolates text input, allows correction, and survives Save and reopening", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page, shortcuts } = window;
  const button = (name: string | RegExp) => page.getByRole("button", { name, exact: true });
  const song = page.getByRole("complementary", { name: "Inspector" }).getByRole("tab", { name: "Song", exact: true });
  const edit = button("Edit song information");
  const dialog = page.getByRole("dialog", { name: "Edit song information" });
  const title = dialog.getByRole("textbox", { name: "Title", exact: true });
  const tab = page.getByRole("tablist", { name: "Open scores", exact: true }).getByRole("tab", { selected: true });
  const apply = () => call<Submitted>(window, "submit", () => button("Apply").click());
  const long = "Lila é & <霧> 🎸 ".repeat(9).trimEnd();

  try {
    const calls: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session") calls.push(request.postDataJSON()?.call);
    });
    const caret = await window.text();
    await song.click();
    await edit.click();
    expect(await title.evaluate((input) => input === document.activeElement)).toBe(true);
    await window.press("1", "2", "Space", "a", "ArrowLeft", shortcuts.copyBars, shortcuts.undo, "Enter");
    await title.fill(long);
    await page.setViewportSize({ width: 720, height: 480 });
    await window.settle();
    expect(await dialog.isVisible()).toBe(true);
    expect(await page.locator(".inspector").count()).toBe(0);
    expect(await title.inputValue()).toBe(long);
    expect(await tab.getAttribute("title")).toBe("Guitar");
    expect(await page.locator(".save-project").isDisabled()).toBe(true);
    expect(calls).toEqual([]);

    await title.fill(" Untrimmed ");
    const refused = (await apply()).value;
    expect(refused).toMatchObject({
      reply: { result: "refused" },
      page: { songMetadata: empty, score: { revision: "0" }, canUndo: false },
    });
    expect(await dialog.getByRole("alert").isVisible()).toBe(true);
    expect(await title.inputValue()).toBe(" Untrimmed ");
    await title.fill(long);
    await dialog.getByRole("textbox", { name: "Music by", exact: true }).fill("Ivo Marsh");
    const info = { title: long, artist: "", author: "Ivo Marsh" };
    const accepted = (await apply()).value;
    expect(accepted.page.songMetadata).toEqual(info);
    expect(await tab.getAttribute("title")).toBe(long);
    expect(await tab.and(page.getByRole("tab", { name: long, exact: true })).count()).toBe(1);
    expect(await page.locator(".sheet .score-heading-title").textContent()).toBe(long);
    expect(await page.locator(".sheet .score-heading-artist").count()).toBe(0);
    expect(await window.text()).toBe(caret);
    expect(await window.hasFocus()).toBe(true);
    expect(
      await tab
        .locator("span")
        .filter({ hasText: long })
        .evaluate((text) => {
          return getComputedStyle(text).textOverflow === "ellipsis" && text.scrollWidth > text.clientWidth;
        }),
    ).toBe(true);

    const saved = await call<ProjectResult>(window, "project", () => button("Save project").click(), "save");
    if (saved.value.kind !== "saved") throw new Error("Missing saved project.");
    const id = saved.value.project.id;
    await button(/^Project library, Project \d+ · Saved$/).click();
    await call<ProjectResult>(window, "project", () => button("Close project…").click(), "closeProject");
    await button(/^Project library, Unsaved score/).click();
    const opened = await call<ProjectResult>(window, "project", () => button(`Open Project ${id}`).click(), "open");
    if (opened.value.kind !== "opened") throw new Error("Missing reopened project.");
    expect(opened.value.page).toMatchObject({ songMetadata: info, canUndo: false, project: { id, dirty: false } });
    expect(opened.value.page.score.session).not.toBe(accepted.page.score.session);
    expect(await tab.getAttribute("title")).toBe(long);
    expect(await tab.and(page.getByRole("tab", { name: long, exact: true })).count()).toBe(1);
    expect(await page.locator(".sheet .score-heading-title").textContent()).toBe(long);
    expect(await page.locator(".sheet .score-heading-artist").count()).toBe(0);

    await button("Inspector").click();
    await song.click();
    await edit.click();
    await window.press("Escape");
    expect(await dialog.count()).toBe(0);
    expect(await song.getAttribute("aria-selected")).toBe("true");
    expect(await window.hasFocus()).toBe(true);

    await edit.click();
    const unchanged = (await apply()).value;
    expect(unchanged).toMatchObject({
      reply: { change: { kind: "unchanged" } },
      page: { songMetadata: info, canUndo: false, project: { id, dirty: false } },
    });
    await edit.click();
    await title.fill("");
    await dialog.getByRole("textbox", { name: "Music by", exact: true }).fill("");
    const cleared = (await apply()).value;
    expect(cleared).toMatchObject({
      reply: { change: { kind: "edited" } },
      page: { songMetadata: empty, canUndo: true, project: { id, dirty: true } },
    });
    expect(await tab.getAttribute("title")).toBe(`Project ${id}`);
    expect(await page.locator(".sheet .score-heading-credits").count()).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
