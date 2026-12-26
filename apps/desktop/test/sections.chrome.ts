import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-section-markers-"));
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

test("an empty bar accepts a section marker and Escape leaves its draft unwritten", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await page.getByRole("button", { name: "Go to track 2 bar 2", exact: true }).click();
    await window.settle();
    const caret = await window.text();
    expect(caret).toMatch(/^Bar 2, /);
    const marker = page.getByRole("button", { name: "Section marker", exact: true });
    const dialog = page.getByRole("dialog", { name: "Edit section marker" });
    let writes = 0;
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") writes++;
    });

    expect(await marker.isEnabled()).toBe(true);
    await marker.focus();
    await window.press("Enter");
    expect(await dialog.getByText("Bar 2", { exact: true }).isVisible()).toBe(true);
    const input = dialog.getByRole("textbox", { name: "Section label" });
    expect(await input.inputValue()).toBe("");
    expect(await page.locator(".save-project").isDisabled()).toBe(true);
    expect(await page.locator(".save-project").getAttribute("title")).toBe("Apply or cancel the open draft first");
    expect(await input.evaluate((element) => element === document.activeElement)).toBe(true);
    const cancel = dialog.getByRole("button", { name: "Cancel", exact: true });
    await window.press("Tab");
    expect(await cancel.evaluate((element) => element === document.activeElement)).toBe(true);
    await window.press("Shift+Tab");
    expect(await input.evaluate((element) => element === document.activeElement)).toBe(true);
    await input.fill("Discarded");
    await window.press("Escape");
    expect(await dialog.count()).toBe(0);
    expect(await window.hasFocus()).toBe(true);
    expect(await window.text()).toBe(caret);

    await window.press("2");
    expect(await marker.isDisabled()).toBe(true);
    await window.press("Escape");
    expect(await marker.isEnabled()).toBe(true);

    const selectBar = page.getByRole("button", { name: "Select bar 2 on all tracks", exact: true });
    await selectBar.click();
    await window.settle();
    expect(await marker.isDisabled()).toBe(true);
    expect(writes).toBe(0);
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
  return { request: response.request().postDataJSON(), value: body.ok };
}

const labelFor = (page: Page) => page.score.measures.find(({ number }) => number === 2)?.section;
const long = "🎸".repeat(32);
const refrain = "霧 🎸";

test("one shared label follows bar 2 through tracks, views, history and a fresh library open", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page, shortcuts } = window;
  const button = (name: string | RegExp) => page.getByRole("button", { name, exact: true });
  const goTo = (track: number) => button(`Go to track ${track} bar 2`);
  const marker = button("Section marker");
  const dialog = page.getByRole("dialog", { name: "Edit section marker" });
  const input = dialog.getByRole("textbox", { name: "Section label" });
  const action = (name: string) => dialog.getByRole("button", { name, exact: true });
  const drawing = page.locator(".editable-score .drawing");
  const ink = () => drawing.getByText(refrain, { exact: true });
  const write = (trigger: () => Promise<unknown>) => call<Submitted>(window, "submit", trigger);

  try {
    await window.choose("guitarDuo");
    const { value: original } = await call<Page>(window, "read", () => goTo(2).click());
    const head = original.score.measures.find(({ number }) => number === 2);
    if (!head) throw new Error("Missing bar 2.");
    expect(head.section).toBeUndefined();
    const caret = await window.text();
    const writes: unknown[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit")
        writes.push(request.postDataJSON());
    });

    await marker.click();
    expect(await action("Apply").isDisabled()).toBe(true);
    expect(await action("Remove").isDisabled()).toBe(true);
    for (const invalid of [" 🎸", "line\u2028break", "bad\u202eorder", `${long}🎸`]) {
      await input.fill(invalid);
      expect(await input.getAttribute("aria-invalid")).toBe("true");
      expect(await action("Apply").isDisabled()).toBe(true);
      await input.press("Enter");
    }
    expect(await dialog.getByRole("alert").innerText()).toBe("Use at most 32 characters.");
    expect(writes).toEqual([]);

    await input.fill(long);
    expect(await action("Apply").isEnabled()).toBe(true);
    const first = await write(() => input.press("Enter"));
    expect(first.request.intent).toMatchObject({
      session: original.score.session,
      expected: original.score.revision,
      action: { do: "edit", edits: [{ do: "setSection", at: { measure: head.measure, number: 2 }, label: long }] },
    });
    expect(first.request.intent.action.edits[0].at).toEqual({ measure: head.measure, number: 2 });
    expect(first.value.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(labelFor(first.value.page)).toBe(long);
    expect(await window.text()).toBe(caret);
    expect(await dialog.count()).toBe(0);
    expect(await window.hasFocus()).toBe(true);
    expect(writes).toHaveLength(1);

    await marker.click();
    expect(await input.inputValue()).toBe(long);
    expect(await action("Apply").isDisabled()).toBe(true);
    await input.fill("");
    expect(await action("Apply").isDisabled()).toBe(true);
    expect(await action("Remove").isEnabled()).toBe(true);
    await input.press("Enter");
    expect(writes).toHaveLength(1);
    await action("Cancel").click();
    expect(await window.hasFocus()).toBe(true);
    expect(writes).toHaveLength(1);

    await button("Staff input").click();
    await window.settle();
    expect(await button("Staff input").getAttribute("aria-pressed")).toBe("true");
    const staffCaret = await window.text();
    await marker.click();
    expect(await input.inputValue()).toBe(long);
    await input.fill(refrain);
    const replacement = await write(() => action("Apply").click());
    expect(labelFor(replacement.value.page)).toBe(refrain);
    expect(await window.text()).toBe(staffCaret);
    expect(await ink().count()).toBe(1);
    expect(await goTo(1).getAttribute("aria-description")).toBe(`Section ${refrain} · Empty`);
    expect(await goTo(2).getAttribute("aria-description")).toBe(`Section ${refrain} · Empty`);

    await goTo(1).click();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 2, /);
    await button("TAB input").click();
    await window.settle();
    expect(await button("TAB input").getAttribute("aria-pressed")).toBe("true");
    expect(await ink().count()).toBe(1);
    const allTracks = page.getByRole("status", { name: "Whole-score location" });
    await button("Whole-score activity").focus();
    await window.press("Home", "ArrowRight");
    expect(await allTracks.innerText()).toBe(`Guitar 1 · Bar 2 · Section ${refrain} · Empty`);

    await marker.click();
    expect(await input.inputValue()).toBe(refrain);
    const removed = await write(() => action("Remove").click());
    expect(removed.request.intent.action.edits).toEqual([
      { do: "setSection", at: { measure: head.measure, number: 2 }, label: "" },
    ]);
    expect(labelFor(removed.value.page)).toBeUndefined();
    expect(await ink().count()).toBe(0);
    expect(labelFor((await window.change(shortcuts.undo)).page)).toBe(refrain);
    expect(await ink().count()).toBe(1);
    expect(labelFor((await window.change(shortcuts.redo)).page)).toBeUndefined();
    expect(await ink().count()).toBe(0);
    expect(labelFor((await window.change(shortcuts.undo)).page)).toBe(refrain);

    const saved = await call<ProjectResult>(window, "project", () => button("Save project").click(), "save");
    if (saved.value.kind !== "saved") throw new Error("Missing saved project.");
    const id = saved.value.project.id;
    await button(/^Project library, Project \d+ · Saved$/).click();
    await call<ProjectResult>(window, "project", () => button("Close project…").click(), "closeProject");
    await button(/^Project library, Unsaved score/).click();
    const opened = await call<ProjectResult>(window, "project", () => button(`Open Project ${id}`).click(), "open");
    if (opened.value.kind !== "opened") throw new Error("Missing reopened project.");
    expect(opened.value.page.score.session).not.toBe(replacement.value.page.score.session);
    expect(opened.value.page).toMatchObject({ canUndo: false, project: { id, dirty: false } });
    expect(labelFor(opened.value.page)).toBe(refrain);

    for (const track of [1, 2]) {
      await goTo(track).click();
      await window.settle();
      expect(await ink().count()).toBe(1);
      await marker.click();
      expect(await input.inputValue()).toBe(refrain);
      await window.press("Escape");
      expect(await window.hasFocus()).toBe(true);
    }
    expect(writes).toHaveLength(6);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
