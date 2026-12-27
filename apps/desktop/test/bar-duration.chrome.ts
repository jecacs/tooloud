import type { Request } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page } from "../src/session/protocol.ts";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(async () => desk?.end());

test("F4 reports an incomplete blank bar and OK returns focus to the score", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const dialog = page.getByRole("dialog", { name: "Check Bar Duration", exact: true });
    const initial = await window.text();
    await sheet.focus();
    await window.press("F4");
    expect(await dialog.isVisible()).toBe(true);
    expect(await dialog.innerText()).toContain("Bar 1, track 1 (Guitar), voice 1 is incomplete.");
    await dialog.getByRole("button", { name: "OK", exact: true }).click();
    expect(await dialog.isVisible()).toBe(false);
    expect(await window.hasFocus()).toBe(true);
    expect(await window.text()).toBe(initial);
  } finally {
    await page.close();
  }
});

test("a complete exercise passes and a later unwritten beat is found without navigating", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const dialog = page.getByRole("dialog", { name: "Check Bar Duration", exact: true });
    await page.getByRole("button", { name: "Whole", exact: true }).click();
    await window.settle();
    await sheet.focus();
    await window.press("0", "ArrowDown", "0", "ArrowUp");
    expect(await window.frets()).toHaveLength(2);
    for (let bar = 2; bar <= 8; bar += 1) {
      await window.goTo(bar);
      await sheet.focus();
      const rest = await window.change("r");
      expect(rest.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    }
    for (const measureCount of [16, 32]) {
      await window.press(window.shortcuts.selectAllBars);
      const duplicated = await window.change(window.shortcuts.duplicateBars);
      expect(duplicated.page.score.measureCount).toBe(measureCount);
    }
    await window.goTo(1);
    const calls: { call: string; page?: { first: number; count: number } }[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session") calls.push(request.postDataJSON());
    });
    await sheet.focus();
    const caret = await window.text();
    await window.press("F4");
    expect(await dialog.getByRole("status").innerText()).toBe("All bars are full.");
    expect(calls.map(({ call, page }) => [call, page?.first, page?.count])).toEqual([
      ["read", 1, 16],
      ["read", 17, 16],
    ]);
    await window.press("Escape");
    expect(await dialog.isVisible()).toBe(false);
    expect(await window.hasFocus()).toBe(true);
    expect(await window.text()).toBe(caret);

    await window.goTo(20);
    const removed = await window.change("Delete");
    expect(removed.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    await window.goTo(1);
    await sheet.focus();
    calls.length = 0;
    const placement = () => sheet.evaluate(({ scrollLeft, scrollTop }) => [scrollLeft, scrollTop]);
    const before = await placement();
    await window.press("F4");
    expect(await dialog.getByRole("status").innerText()).toBe("Bar 20, track 1 (Guitar), voice 1 is incomplete.");
    expect(calls.map(({ call, page }) => [call, page?.first, page?.count])).toEqual([
      ["read", 1, 16],
      ["read", 17, 16],
    ]);
    await dialog.getByRole("button", { name: "OK", exact: true }).click();
    expect(await window.text()).toBe(caret);
    expect(await placement()).toEqual(before);
    expect(await window.hasFocus()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("modified, repeated and unfocused keys leave a pending fret untouched", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    const dialog = page.getByRole("dialog", { name: "Check Bar Duration", exact: true });
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const calls: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session") calls.push(request.postDataJSON().call);
    });
    await page.getByLabel("Bar", { exact: true }).focus();
    await window.press("F4");
    await sheet.focus();
    await window.press("Shift+F4");
    await sheet.evaluate((target) => {
      target.dispatchEvent(new KeyboardEvent("keydown", { key: "F4", bubbles: true, repeat: true }));
      target.dispatchEvent(new KeyboardEvent("keydown", { key: "F4", bubbles: true, isComposing: true }));
    });
    await window.press("1");
    const pending = await window.text();
    await window.press("F4");
    expect(await dialog.isVisible()).toBe(false);
    expect(await window.text()).toBe(pending);
    expect(calls).toEqual([]);
    const written = await window.change("Enter");
    expect(written.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(await window.text()).toContain("string 1 fret 1");
    expect(calls).toEqual(["submit"]);
  } finally {
    await page.close();
  }
});

test.each(["Escape", "timeout"])("a stalled read retired by %s cannot publish or prevent a retry", async (end) => {
  const window = await desk.open();
  const { page } = window;
  let release = () => {};
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  try {
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const dialog = page.getByRole("dialog", { name: "Check Bar Duration", exact: true });
    const status = dialog.getByRole("status");
    let reads = 0;
    await page.route("**/session", async (route) => {
      if (route.request().postDataJSON().call !== "read" || ++reads !== 1) return route.continue();
      await wait;
      await route.fulfill({ json: { error: { reason: "closedSession", message: "Stale read" } } });
    });
    await sheet.focus();
    await page.keyboard.press("F4");
    await dialog.waitFor();
    await status.getByText("Checking bars…", { exact: true }).waitFor();
    if (end === "timeout") {
      await status.getByText("The score could not be checked in time.", { exact: true }).waitFor({ timeout: 8000 });
      await dialog.getByRole("button", { name: "OK", exact: true }).click();
    } else {
      await page.keyboard.press("Escape");
    }
    expect(await dialog.isVisible()).toBe(false);
    expect(await window.hasFocus()).toBe(true);
    expect(reads).toBe(1);
    await page.keyboard.press("F4");
    const gap = "Bar 1, track 1 (Guitar), voice 1 is incomplete.";
    await status.getByText(gap, { exact: true }).waitFor();
    release();
    await window.settle();
    expect(await status.innerText()).toBe(gap);
    expect(reads).toBe(2);
    await window.press("Escape");
    expect(await dialog.isVisible()).toBe(false);
    expect(await window.hasFocus()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await page.close();
  }
});

test("a failed read reports that checking failed", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    await page.route("**/session", (route) =>
      route.request().postDataJSON().call === "read"
        ? route.fulfill({ json: { error: { reason: "closedSession", message: "No open score" } } })
        : route.continue(),
    );
    await page.getByRole("application", { name: "Score", exact: true }).focus();
    await window.press("F4");
    const dialog = page.getByRole("dialog", { name: "Check Bar Duration", exact: true });
    expect(await dialog.getByRole("status").innerText()).toBe("The score could not be checked.");
    await window.press("Escape");
    expect(await window.hasFocus()).toBe(true);
  } finally {
    await page.close();
  }
});

test("F4 leaves the active song information dialog alone", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    await page.getByRole("tab", { name: "Song", exact: true }).click();
    await page.getByRole("button", { name: "Edit song information", exact: true }).click();
    const song = page.getByRole("dialog", { name: "Edit song information", exact: true });
    const check = page.getByRole("dialog", { name: "Check Bar Duration", exact: true });
    const title = song.getByRole("textbox", { name: "Title", exact: true });
    await title.fill("Pencil Exercise");
    let reads = 0;
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON().call === "read") reads += 1;
    });
    await window.press("F4");
    expect(await song.isVisible()).toBe(true);
    expect(await title.inputValue()).toBe("Pencil Exercise");
    expect(await check.isVisible()).toBe(false);
    expect(reads).toBe(0);
  } finally {
    await page.close();
  }
});

test("the duration dialog refuses a forced chooser event and retires its scan on Escape", async () => {
  const window = await desk.open();
  const { page } = window;
  let release = () => {};
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  const sessionCall = (request: Request, name: string) =>
    new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === name;
  try {
    const dialog = page.getByRole("dialog", { name: "Check Bar Duration", exact: true });
    const picker = page.locator('select[aria-label="Open a score"]');
    const activeTab = page.locator('[role="tablist"][aria-label="Open scores"] [aria-selected="true"]');
    const original = await activeTab.getAttribute("data-document");
    if (!original) throw new Error("Missing the initial score session");

    const opens: Request[] = [];
    let held: { request: Request; score: Page } | undefined;
    page.on("request", (request) => {
      if (sessionCall(request, "open")) opens.push(request);
    });
    await page.route("**/session", async (route) => {
      const request = route.request();
      if (held || !sessionCall(request, "read")) return route.continue();
      const response = await route.fetch();
      const { ok: score } = (await response.json()) as { ok?: Page };
      if (!score) throw new Error("The duration check did not reach Rust");
      held = { request, score };
      await wait;
      await route.fulfill({ response });
    });
    expect(await window.hasFocus()).toBe(true);
    await page.keyboard.press("F4");
    await dialog.getByText("Checking bars…", { exact: true }).waitFor();
    await expect.poll(() => held?.score.score.session).toBe(original);
    if (!held) throw new Error("Missing the held duration check");
    const oldRequest = held.request;

    // Dispatch the chooser event directly while the modal owns user input.
    await picker.evaluate((select: HTMLSelectElement) => {
      select.value = "electricGuitar7";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(await activeTab.getAttribute("data-document")).toBe(original);
    expect(await dialog.getByRole("status").innerText()).toBe("Checking bars…");
    expect(opens).toEqual([]);

    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "hidden" });
    expect(await window.hasFocus()).toBe(true);

    // Keep the old response held through opening and checking the new score.
    const [opened] = await Promise.all([
      page.waitForResponse((response) => sessionCall(response.request(), "open")),
      picker.selectOption("electricGuitar7"),
    ]);
    const { ok: electric } = (await opened.json()) as { ok?: Page };
    if (!electric) throw new Error("The Electric 7 score did not open");
    expect(electric.score.session).not.toBe(original);
    await page.getByRole("tab", { selected: true, name: "Electric 7", exact: true }).waitFor();
    expect(await activeTab.getAttribute("data-document")).toBe(electric.score.session);
    await expect.poll(() => window.hasFocus()).toBe(true);
    const [freshRead] = await Promise.all([
      page.waitForResponse(
        (response) =>
          sessionCall(response.request(), "read") &&
          response.request().postDataJSON().session === electric.score.session,
      ),
      page.keyboard.press("F4"),
    ]);
    expect(await freshRead.json()).toMatchObject({ ok: { score: { session: electric.score.session } } });
    const result = "Bar 1, track 1 (Electric 7), voice 1 is incomplete.";
    await dialog.getByText(result, { exact: true }).waitFor();

    const [late] = await Promise.all([
      page.waitForResponse((response) => response.request() === oldRequest),
      Promise.resolve().then(release),
    ]);
    expect(await late.json()).toMatchObject({ ok: { score: { session: original } } });
    await window.settle();
    expect(opens).toHaveLength(1);
    expect(await dialog.getByRole("status").innerText()).toBe(result);
    await window.press("Escape");
    expect(await dialog.isVisible()).toBe(false);
    expect(await window.hasFocus()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await page.close();
  }
});
