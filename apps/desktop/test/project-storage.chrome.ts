import { mkdir, mkdtemp, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type {
  ProjectResult,
  RestoreVersionResult,
  SavedVersionComparison,
  Submitted,
} from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-project-storage-"));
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

async function answer<T>(window: Window, call: string, action: string | undefined, run: () => Promise<unknown>) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === call && (action === undefined || request?.action === action);
    }),
    run(),
  ]);
  const body = (await response.json()) as { ok: T } | { error: { reason: string; message: string } };
  await window.settle();
  return body;
}

async function accepted<T>(window: Window, call: string, action: string | undefined, run: () => Promise<unknown>) {
  const body = await answer<T>(window, call, action, run);
  if ("error" in body) throw new Error(body.error.message);
  return body.ok;
}

async function title(window: Window, text: string) {
  const song = window.page.getByRole("complementary", { name: "Inspector" }).getByRole("tab", {
    name: "Song",
    exact: true,
  });
  const dialog = window.page.getByRole("dialog", { name: "Edit song information" });
  await song.click();
  await button(window, "Edit song information").click();
  await dialog.getByRole("textbox", { name: "Title", exact: true }).fill(text);
  return accepted<Submitted>(window, "submit", undefined, () =>
    dialog.getByRole("button", { name: "Apply", exact: true }).click(),
  );
}

async function save(window: Window) {
  const result = await accepted<ProjectResult>(window, "project", "save", () => button(window, "Save project").click());
  if (result.kind !== "saved") throw new Error("Missing Save receipt.");
  return result.version;
}

test("title-only Saves compare and Restore through the mounted window", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    await window.change("3", "Enter");
    const first = await title(window, "First title");
    const before = await save(window);
    const second = await title(window, "Second title");
    const after = await save(window);
    expect(second.page.score.parts).toEqual(first.page.score.parts);
    expect(second.page.songMetadata?.title).toBe("Second title");

    const libraryButton = button(window, /^Project library,/u);
    if ((await libraryButton.getAttribute("aria-expanded")) !== "true") await libraryButton.click();
    await accepted(window, "project", "listVersions", () => button(window, "Saved versions").click());
    const panel = page.getByRole("region", { name: "Saved versions", exact: true });
    const firstChoice = panel.getByRole("combobox", { name: "Before", exact: true });
    const secondChoice = panel.getByRole("combobox", { name: "After", exact: true });
    await firstChoice.selectOption(before);
    await secondChoice.selectOption(after);
    const comparison = await accepted<SavedVersionComparison>(window, "project", "compareVersions", () =>
      button(window, "Compare Saves").click(),
    );
    expect(comparison).toMatchObject({
      before,
      after,
      head: after,
      songMetadataChanged: true,
      unchanged: false,
      timelineChanged: false,
      scoreChanged: false,
      mediaChanged: false,
      notes: { added: 0, removed: 0, changed: 0, sample: [] },
      events: { added: 0, removed: 0, changed: 0, sample: [] },
    });
    expect(await panel.getByRole("status").filter({ hasText: "Affected areas · Song information" }).count()).toBe(1);

    // Check the window's limit notice independently of the size fixtures at the storage boundary.
    const limit = "These Saves exceed the 2 MiB combined stored snapshot limit for comparison.";
    await page.route("**/session", async (route) => {
      if (route.request().postDataJSON()?.action !== "compareVersions") return route.continue();
      await route.fulfill({ json: { error: { reason: "savedComparisonTooLarge", message: limit } } });
    });
    const refused = await answer(window, "project", "compareVersions", () => button(window, "Compare Saves").click());
    expect(refused).toEqual({ error: { reason: "savedComparisonTooLarge", message: limit } });
    expect(await panel.getByRole("alert").textContent()).toBe(limit);
    await page.unroute("**/session");

    await button(window, "Restore Save 1…").click();
    const dialog = window.page.getByRole("dialog", { name: "Restore Save 1?" });
    const restored = await accepted<RestoreVersionResult>(window, "project", "restoreVersion", () =>
      dialog.getByRole("button", { name: "Restore Save", exact: true }).click(),
    );
    expect(restored).toMatchObject({
      source: before,
      head: after,
      reply: { change: { kind: "edited" } },
      page: { songMetadata: { title: "First title" }, project: { dirty: true } },
    });
    expect(restored.page.score.parts).toEqual(second.page.score.parts);
    const tab = page.getByRole("tablist", { name: "Open scores", exact: true }).getByRole("tab", { selected: true });
    expect(await tab.getAttribute("title")).toBe("First title");
    await page.getByRole("application", { name: "Score", exact: true }).focus();
    const undo = await window.change(window.shortcuts.undo);
    expect(undo.page.songMetadata?.title).toBe("Second title");
    expect(undo.page.project?.dirty).toBe(false);
    expect(undo.page.score.parts).toEqual(second.page.score.parts);
    expect(await tab.getAttribute("title")).toBe("Second title");
    expect((await window.frets()).map(({ text }) => text)).toEqual(["3"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("opening an incomplete first Save explains the retained slot", async () => {
  const slot = join(library, "99");
  await mkdir(slot, { mode: 0o700 });
  const window = await desk.open();
  try {
    await button(window, /^Project library,/u).click();
    const opened = await answer(window, "project", "open", () => button(window, "Open Project 99").click());
    expect(opened).toMatchObject({
      error: {
        reason: "projectStorageFailed",
        message: expect.stringContaining("Its files have been kept"),
      },
    });
    expect(
      await window.page.getByText(/This project slot does not yet contain a readable Save or recovery record/).count(),
    ).toBeGreaterThan(0);
    expect(await readdir(slot)).toEqual([]);
    expect(await button(window, "Check Project Open result").count()).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
