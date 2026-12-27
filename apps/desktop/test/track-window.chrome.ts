import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { GuitarPreset, Intent, Page, PageRequest, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const track = (window: Window) => window.page.getByRole("tabpanel", { name: "Track", exact: true });
const sheet = (window: Window) => window.page.getByRole("application", { name: "Score", exact: true });
const opener = (window: Window) => track(window).getByRole("button", { name: "Track actions", exact: true });
const menu = (window: Window) => window.page.getByRole("dialog", { name: "Track actions", exact: true });
const confirmation = (window: Window) => window.page.getByRole("dialog", { name: /^Delete track \d+\?$/ });
const activeTab = (window: Window) =>
  window.page.getByRole("tablist", { name: "Open scores" }).getByRole("tab", {
    selected: true,
  });

async function actions(window: Window) {
  await expect.poll(() => opener(window).isEnabled()).toBe(true);
  await opener(window).press("Enter");
  await menu(window).waitFor();
  return menu(window);
}

async function submitted(window: Window, run: () => Promise<unknown>) {
  const [response] = await Promise.all([
    window.page.waitForResponse(
      (answer) => answer.url().endsWith("/session") && answer.request().postDataJSON().call === "submit",
    ),
    run(),
  ]);
  const { ok } = (await response.json()) as { ok: Submitted };
  expect(ok.reply.result).toBe("done");
  await window.settle();
  return ok.page;
}

async function add(window: Window, preset: GuitarPreset) {
  const dialog = await actions(window);
  await dialog.getByRole("combobox", { name: "Guitar preset", exact: true }).selectOption(preset);
  return submitted(window, () => dialog.getByRole("button", { name: "Add guitar", exact: true }).click());
}

const ids = (page: Page) => page.score.parts.map(({ part }) => part);
const notes = (part: Page["score"]["parts"][number] | undefined) =>
  part?.staves.flatMap(({ bars }) =>
    bars.flatMap(({ voices }) =>
      voices.flatMap(({ cells }) =>
        cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes.map(({ note }) => note) : [])),
      ),
    ),
  );

test("track actions add blank presets, move a populated sparse voice and confirm the named deletion", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const documentId = await activeTab(window).getAttribute("data-document");
    const initial = await actions(window);
    expect(
      await initial
        .getByRole("option")
        .evaluateAll((options) => options.map((option) => (option as HTMLOptionElement).value)),
    ).toEqual(["guitar", "electricGuitar6", "electricGuitar7", "electricGuitar8", "electricGuitar9"]);
    expect(await initial.getByRole("button", { name: "Move up" }).isDisabled()).toBe(true);
    await initial.getByRole("button", { name: "Close", exact: true }).click();
    const standard = await add(window, "guitar");
    const electric = await add(window, "electricGuitar9");
    expect(await activeTab(window).getAttribute("data-document")).toBe(documentId);
    const [first, middle, third, fourth] = electric.score.parts;
    if (!first || !middle || !third || !fourth) throw new Error("Missing original or appended track.");
    expect(electric.score.measureCount).toBe(20);
    expect(notes(first)).toHaveLength(1);
    expect(notes(middle)).toHaveLength(2);
    expect(notes(third)).toEqual([]);
    expect(notes(fourth)).toEqual([]);
    expect(third.instrument).toMatchObject({ kind: "fretted", highestFret: 22 });
    expect(fourth.instrument).toMatchObject({
      kind: "fretted",
      highestFret: 24,
      electricGuitar: true,
      strings: expect.any(Array),
    });
    expect(fourth.instrument.kind === "fretted" && fourth.instrument.strings).toHaveLength(9);
    expect(ids(standard)).toEqual([first.part, middle.part, third.part]);
    expect(electric.staff).toBe(fourth.staves[0]?.staff);

    await track(window).getByRole("button", { name: "Select track 2", exact: true }).click();
    await window.settle();
    const voice4 = button(window, "Voice 4");
    await expect.poll(() => voice4.isEnabled()).toBe(true);
    const slot = await submitted(window, () => voice4.click());
    expect(slot.voice).toBe(4);
    await window.goTo(20);
    await sheet(window).focus();
    await window.press("ArrowDown");
    const offPage = await window.change("7", "Enter");
    const offPageNote = notes(offPage.page.score.parts[1])?.at(-1);
    expect(offPageNote).toBeTruthy();
    await window.goTo(1);
    await sheet(window).focus();
    const global = page.getByRole("region", { name: "Global view" });
    const row2 = global.getByRole("rowheader", { name: "Guitar 2", exact: true });
    const solo2 = row2.getByRole("button", { name: "Solo track 2 (Guitar 2)", exact: true });
    await solo2.click();
    await row2.getByRole("slider", { name: "Preview pan for track 2 (Guitar 2)" }).press("End");
    const move = await actions(window);
    const moved = await submitted(window, () => move.getByRole("button", { name: "Move down", exact: true }).click());
    expect(ids(moved)).toEqual([first.part, third.part, middle.part, fourth.part]);
    expect([moved.staff, moved.voice]).toEqual([middle.staves[0]?.staff, 4]);
    expect(notes(moved.score.parts[2])).toEqual(notes(middle));
    const row3 = global.getByRole("rowheader", { name: "Guitar 3", exact: true });
    const solo3 = row3.getByRole("button", { name: "Solo track 3 (Guitar 3)", exact: true });
    expect(await solo3.getAttribute("aria-pressed")).toBe("true");
    expect(await row3.getByRole("slider", { name: "Preview pan for track 3 (Guitar 3)" }).inputValue()).toBe("100");
    expect(await row2.getByRole("slider", { name: "Preview pan for track 2 (Guitar 2)" }).inputValue()).toBe("0");

    await sheet(window).focus();
    await window.press(window.shortcuts.extendBars);
    const range = page.getByRole("status", { name: "Bar action scope", exact: true });
    const rangeText = await range.innerText();
    expect(rangeText).toMatch(/bars 1[–-]2/);
    await track(window).getByRole("button", { name: "Select track 1", exact: true }).click();
    await window.settle();
    expect(await button(window, "Voice 1").getAttribute("aria-current")).toBe("true");
    expect(await range.innerText()).toBe(rangeText);
    expect(await opener(window).isDisabled()).toBe(true);
    await sheet(window).focus();
    await window.press("Escape");
    await track(window).getByRole("button", { name: "Select track 3", exact: true }).click();
    await window.settle();

    const calls: Intent[] = [];
    page.on("request", (request) => {
      if (!request.url().endsWith("/session")) return;
      const call = request.postDataJSON();
      if (call.call === "submit") calls.push(call.intent);
    });
    let dialog = await actions(window);
    await dialog.getByRole("button", { name: "Delete track", exact: true }).click();
    const confirm = confirmation(window);
    expect(await confirm.innerText()).toMatch(/Guitar 3.*every note.*all bars.*shared bar grid/s);
    expect(
      await confirm
        .getByRole("button", { name: "Cancel", exact: true })
        .evaluate((element) => element === document.activeElement),
    ).toBe(true);
    if (process.env.OUT) await page.screenshot({ path: join(process.env.OUT, "screens", "wide-track-delete.png") });
    await page.keyboard.press("Escape");
    await confirm.waitFor({ state: "detached" });
    expect(await opener(window).evaluate((element) => element === document.activeElement)).toBe(true);
    expect(calls).toEqual([]);

    dialog = await actions(window);
    await dialog.getByRole("button", { name: "Delete track", exact: true }).click();
    const deleted = await submitted(window, () => confirm.getByRole("button", { name: "Delete", exact: true }).click());
    expect(calls.map(({ action }) => action)).toEqual([{ do: "deletePart", part: middle.part, confirmed: true }]);
    expect(ids(deleted)).toEqual([first.part, third.part, fourth.part]);
    expect(deleted.staff).toBe(fourth.staves[0]?.staff);
    expect(deleted.voice).toBe(1);
    expect(deleted.score.measures).toEqual(electric.score.measures);
    expect(
      await global
        .getByRole("button", { name: /^Solo track/ })
        .evaluateAll((items) => items.every((item) => item.getAttribute("aria-pressed") === "false")),
    ).toBe(true);

    const restored = await window.change(window.shortcuts.undo);
    expect(ids(restored.page)).toEqual(ids(moved));
    expect(await solo3.getAttribute("aria-pressed")).toBe("false");
    expect(await row3.getByRole("slider", { name: "Preview pan for track 3 (Guitar 3)" }).inputValue()).toBe("0");
    await track(window).getByRole("button", { name: "Select track 3", exact: true }).click();
    await window.settle();
    const [last] = await Promise.all([
      page.waitForResponse(
        (response) => response.url().endsWith("/session") && response.request().postDataJSON().call === "read",
      ),
      window.goTo(20),
    ]);
    const { ok: lastPage } = (await last.json()) as { ok: Page };
    expect(notes(lastPage.score.parts[2])).toContain(offPageNote);
    const redone = await window.change(window.shortcuts.redo);
    expect(ids(redone.page)).toEqual(ids(deleted));
    expect(redone.page.score.measureCount).toBe(20);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("minimum-size window keeps the eight-track switcher and honours both track limits", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  try {
    await window.togglePane("Inspector");
    let dialog = await actions(window);
    for (const name of ["Move up", "Move down", "Delete track"]) {
      expect(await dialog.getByRole("button", { name, exact: true }).isDisabled()).toBe(true);
    }
    await page.keyboard.press("Escape");
    for (let count = 2; count <= 8; count += 1) {
      const result = await add(window, count === 8 ? "electricGuitar8" : "guitar");
      expect(result.score.parts).toHaveLength(count);
    }
    dialog = await actions(window);
    expect(await dialog.getByRole("button", { name: "Add guitar", exact: true }).isDisabled()).toBe(true);
    expect(await dialog.getByRole("button", { name: "Move down", exact: true }).isDisabled()).toBe(true);
    if (process.env.OUT) await page.screenshot({ path: join(process.env.OUT, "screens", "compact-track-actions.png") });
    await page.keyboard.press("Escape");
    await window.togglePane("Inspector");
    const fallback = page.locator(".document-strip .track-buttons");
    const first = fallback.getByRole("button", { name: "Select track 1", exact: true });
    const last = fallback.getByRole("button", { name: "Select track 8", exact: true });
    expect(await last.getAttribute("aria-pressed")).toBe("true");
    await first.focus();
    expect(await first.evaluate((element) => element === document.activeElement)).toBe(true);
    await page.keyboard.press("Enter");
    await window.settle();
    expect(await first.getAttribute("aria-pressed")).toBe("true");
    expect(await last.getAttribute("aria-pressed")).toBe("false");
    await last.focus();
    expect(await last.evaluate((element) => element === document.activeElement)).toBe(true);
    await page.keyboard.press("Space");
    await window.settle();
    expect(await first.getAttribute("aria-pressed")).toBe("false");
    expect(await last.getAttribute("aria-pressed")).toBe("true");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(720);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a lost delete remains checkable after resize and recovers the same Rust receipt", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const dialog = await actions(window);
    const calls: { intent: Intent; page: PageRequest }[] = [];
    const acknowledged: Submitted[] = [];
    let pass = false;
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request.call === "submit" && request.intent.action.do === "deletePart") {
        calls.push({ intent: request.intent, page: request.page });
        const response = await route.fetch();
        const { ok } = (await response.json()) as { ok: Submitted };
        acknowledged.push(ok);
        if (pass) await route.fulfill({ response });
        else await route.fulfill({ status: 200, json: { ok: null } });
      } else if (request.call === "read" && !pass && calls.length > 0) {
        await route.fulfill({ status: 200, json: { ok: null } });
      } else {
        await route.continue();
      }
    });
    await dialog.getByRole("button", { name: "Delete track", exact: true }).click();
    await confirmation(window).getByRole("button", { name: "Delete", exact: true }).click();
    const check = button(window, "Check edit result");
    await check.waitFor();
    expect(calls).toHaveLength(2);
    expect(calls[0]).toEqual(calls[1]);
    expect(await opener(window).isDisabled()).toBe(true);
    expect(await button(window, "Voice 4").isDisabled()).toBe(true);
    expect(await button(window, "Edit capo").isDisabled()).toBe(true);
    expect(await button(window, "New score").isDisabled()).toBe(true);
    expect(await track(window).getByRole("button", { name: "Select track 2" }).count()).toBe(1);
    await page.keyboard.press("Escape");
    await page.setViewportSize({ width: 720, height: 480 });
    await track(window).waitFor({ state: "hidden" });
    expect(await track(window).isVisible()).toBe(false);
    expect(await check.isVisible()).toBe(true);
    pass = true;
    await check.press("Enter");
    await check.waitFor({ state: "detached" });
    await window.settle();
    expect(calls).toHaveLength(3);
    expect(calls[2]).toEqual(calls[0]);
    expect(new Set(acknowledged.map(({ page }) => page.score.revision)).size).toBe(1);
    expect(new Set(acknowledged.map(({ page }) => page.lastOperation))).toEqual(new Set([calls[0]?.intent.operation]));
    expect(acknowledged.map(({ page }) => page.score.parts.length)).toEqual([1, 1, 1]);
    expect(await window.hasFocus()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
