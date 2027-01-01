import { afterAll, beforeAll, expect, test } from "vitest";
import type { Intent, Page } from "../src/session/protocol.ts";
import { Desk } from "./chrome.ts";
import { deferred } from "./guitar-test.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(async () => desk?.end());

test("a fret pressed while another tab opens stays on the owning score", async () => {
  const window = await desk.open();
  const { page } = window;
  const held = deferred<Page>();
  const release = deferred<void>();
  const submitted: Intent[] = [];
  const list = page.getByRole("tablist", { name: "Open scores" });
  const selected = list.getByRole("tab", { selected: true });
  const original = await selected.getAttribute("data-document");
  try {
    await page.route("**/session", async (route) => {
      const body = route.request().postDataJSON();
      if (body.call === "submit") submitted.push(body.intent);
      if (body.call !== "open" || body.score !== "guitar") return route.continue();
      expect(body.documentOperation).toMatch(/^[a-f0-9]{32}$/u);
      const response = await route.fetch();
      const answer = (await response.json()) as { ok: Page };
      held.resolve(answer.ok);
      await release.promise;
      await route.fulfill({ response });
    });
    await page.getByRole("application", { name: "Score" }).focus();
    await page.getByRole("button", { name: "New score", exact: true }).click();
    const opened = await held.promise;
    expect(opened.score.session).not.toBe(original);
    expect(opened.score.revision).toBe("0");
    await expect.poll(() => selected.getAttribute("data-document")).toBe(original);
    await page.getByRole("application", { name: "Score" }).focus();
    await page.keyboard.press("3");
    await page.keyboard.press("Enter");
    await expect.poll(() => submitted.length).toBe(1);
    expect(submitted[0]).toMatchObject({ session: original, expected: "0" });
    release.resolve();
    await window.settle();
    expect(
      await list.getByRole("tab").evaluateAll((tabs) => tabs.map((tab) => tab.getAttribute("data-document"))),
    ).toEqual([original, opened.score.session]);
    expect(await selected.getAttribute("data-document")).toBe(opened.score.session);
    expect(await window.text()).toContain("empty");
    const result = await window.change("7");
    expect(result.page.score).toMatchObject({ session: opened.score.session, revision: "1" });
    expect(submitted).toHaveLength(2);
    expect(submitted[1]).toMatchObject({ session: opened.score.session, expected: "0" });
    await list.locator(`[data-document="${original}"]`).click();
    await window.settle();
    expect(await window.text()).toContain("string 1 fret 3");
    const undoA = await window.change(window.shortcuts.undo);
    expect(undoA.page).toMatchObject({ score: { session: original, revision: "2" }, canUndo: false, canRedo: true });
    expect(await window.text()).toContain("empty");
    await list.locator(`[data-document="${opened.score.session}"]`).click();
    await window.settle();
    expect(await window.text()).toContain("string 1 fret 7");
    const undoB = await window.change(window.shortcuts.undo);
    expect(undoB.page).toMatchObject({
      score: { session: opened.score.session, revision: "2" },
      canUndo: false,
      canRedo: true,
    });
    expect(await window.text()).toContain("empty");
  } finally {
    release.resolve();
    await page.close();
  }
});

test.each(["before B opens its layout", "before B publishes its edit", "after B publishes its edit"] as const)(
  "a late drawing leaves active hit targeting intact (old completes %s)",
  async (order) => {
    const window = await desk.open({ path: "test/chrome/slow-desk.html" });
    const { page } = window;
    const list = page.getByRole("tablist", { name: "Open scores" });
    const selected = list.getByRole("tab", { selected: true });
    const layout = async (index: number) => {
      await expect.poll(() => page.evaluate(() => globalThis.window.deskLayouts.length)).toBeGreaterThan(index);
      return page.evaluate((which) => {
        const draw = globalThis.window.deskLayouts[which];
        if (!draw) throw new Error("Missing requested layout.");
        const { session, revision, completed } = draw;
        return { session, revision, completed };
      }, index);
    };
    const finish = async (index: number, session: string, revision: string) => {
      expect(await layout(index)).toEqual({ session, revision, completed: false });
      await page.evaluate((which) => globalThis.window.deskLayouts[which]?.finish(), index);
      await expect.poll(() => layout(index)).toEqual({ session, revision, completed: true });
      await window.settle();
    };
    try {
      const a = await selected.getAttribute("data-document");
      if (!a) throw new Error("No first document.");
      await finish(0, a, "0");
      await window.press("ArrowRight", "ArrowRight");
      const [oldTarget] = await window.marks("caret");
      if (!oldTarget) throw new Error("No target from the old layout.");
      await window.press("ArrowLeft", "ArrowLeft");
      const first = await window.change("3");
      expect(first.page.score).toMatchObject({ session: a, revision: "1" });
      expect(await layout(1)).toMatchObject({ session: a, revision: "1" });
      await page.getByRole("button", { name: "New score", exact: true }).click();
      await window.settle();
      const b = await selected.getAttribute("data-document");
      if (!b || b === a) throw new Error("No separate second document.");
      expect(await list.getByRole("tab").count()).toBe(2);
      if (order === "before B opens its layout") {
        await finish(1, a, "1");
        const before = await window.text();
        await page.mouse.click(oldTarget.x, oldTarget.y);
        expect(await window.text()).toBe(before);
        expect(await window.frets()).toEqual([]);
      }
      await finish(2, b, "0");
      const second = await window.change("7");
      expect(second.page.score).toMatchObject({ session: b, revision: "1" });
      if (order === "before B publishes its edit") {
        await finish(1, a, "1");
        const before = await window.text();
        // B has a new score revision but still displays its older drawing.
        await page.mouse.click(oldTarget.x, oldTarget.y);
        expect(await window.text()).toBe(before);
      }
      await finish(3, b, "1");
      if (order === "after B publishes its edit") {
        const rendered = await window.frets();
        const caret = await window.marks("caret");
        expect(rendered.map(({ text }) => text)).toEqual(["7"]);
        await finish(1, a, "1");
        expect(await window.frets()).toEqual(rendered);
        expect(await window.marks("caret")).toEqual(caret);
      }
      expect(await selected.getAttribute("data-document")).toBe(b);
      const [bHit] = await window.frets();
      expect(bHit?.text).toBe("7");
      await window.press("ArrowRight");
      expect(await window.text()).toContain("beat 2");
      await window.click(bHit);
      expect(await window.text()).toContain("beat 1");
      expect(await window.text()).toContain("fret 7");
      await list.locator(`[data-document="${a}"]`).click();
      await finish(4, a, "1");
      expect((await window.frets()).map(({ text }) => text)).toEqual(["3"]);
    } finally {
      await page.close();
    }
  },
);

test("switching tabs during a committed but held edit reconciles only its owning score", async () => {
  const window = await desk.open();
  const { page } = window;
  const held = deferred<Page>();
  const release = deferred<void>();
  const reconciled = deferred<Page>();
  const edits: Intent[] = [];
  const list = page.getByRole("tablist", { name: "Open scores" });
  const selected = list.getByRole("tab", { selected: true });
  const a = await selected.getAttribute("data-document");
  try {
    await page.getByRole("button", { name: "New score", exact: true }).click();
    await window.settle();
    const b = await selected.getAttribute("data-document");
    expect(b).not.toBe(a);
    await list.locator(`[data-document="${a}"]`).click();
    await window.settle();
    await page.route("**/session", async (route) => {
      const body = route.request().postDataJSON();
      if (body.call === "read" && body.session === a) {
        const response = await route.fetch();
        const answer = (await response.json()) as { ok: Page };
        reconciled.resolve(answer.ok);
        await route.fulfill({ response });
        return;
      }
      if (body.call !== "submit" || body.intent.session !== a) return route.continue();
      edits.push(body.intent);
      if (edits.length !== 1) return route.continue();
      const response = await route.fetch();
      const answer = (await response.json()) as { ok: { page: Page } };
      held.resolve(answer.ok.page);
      await release.promise;
      await route.fulfill({ response });
    });
    await page.getByRole("application", { name: "Score" }).focus();
    await page.keyboard.press("3");
    expect((await held.promise).score).toMatchObject({ session: a, revision: "1" });
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("4");
    await list.locator(`[data-document="${b}"]`).click();
    expect(await selected.getAttribute("data-document")).toBe(b);
    expect(await window.text()).toContain("empty");
    release.resolve();
    const checked = await reconciled.promise;
    expect(checked).toMatchObject({ score: { session: a, revision: "1" }, canUndo: true, canRedo: false });
    await window.settle();
    expect(edits).toHaveLength(1);
    expect(await selected.getAttribute("data-document")).toBe(b);
    const editB = await window.change("7");
    expect(editB.page).toMatchObject({ score: { session: b, revision: "1" }, canUndo: true, canRedo: false });
    await list.locator(`[data-document="${a}"]`).click();
    await window.settle();
    expect(await window.text()).toContain("beat 1");
    expect(await window.text()).toContain("fret 3");
  } finally {
    release.resolve();
    await page.close();
  }
});

test("switching tabs during a held caret reply retires the old placement", async () => {
  const window = await desk.open();
  const { page } = window;
  const held = deferred<Page>();
  const release = deferred<void>();
  const list = page.getByRole("tablist", { name: "Open scores" });
  const selected = list.getByRole("tab", { selected: true });
  const b = await selected.getAttribute("data-document");
  try {
    await window.choose("longGuitar");
    const a = await selected.getAttribute("data-document");
    expect(a).not.toBe(b);
    const originalCaret = await window.text();
    await page.route("**/session", async (route) => {
      const body = route.request().postDataJSON();
      if (body.call !== "read" || body.session !== a || body.page.first < 50) return route.continue();
      const response = await route.fetch();
      const answer = (await response.json()) as { ok: Page };
      held.resolve(answer.ok);
      await release.promise;
      await route.fulfill({ response });
    });
    const field = page.getByLabel("Bar", { exact: true });
    await field.fill("200");
    await field.press("Enter");
    const old = await held.promise;
    expect(old.score.session).toBe(a);
    expect(old.stops[old.caret]?.number).toBe(200);
    await list.locator(`[data-document="${b}"]`).click();
    expect(await selected.getAttribute("data-document")).toBe(b);
    release.resolve();
    await window.settle();
    expect(await window.text()).toContain("Bar 1, beat 1, string 1: empty");
    await list.locator(`[data-document="${a}"]`).click();
    await window.settle();
    expect(await window.text()).toBe(originalCaret);
  } finally {
    release.resolve();
    await page.close();
  }
});
