import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const sheet = (window: Window) => window.page.getByRole("application", { name: "Score", exact: true });
const button = (window: Window, name: string) => window.page.getByRole("button", { name, exact: true });
const next = "Control+Alt+ArrowRight";
const previous = "Control+Alt+ArrowLeft";
const globalView = (window: Window) => window.page.getByRole("region", { name: "Global view", exact: true });
const barStatus = (window: Window) => window.page.locator(".bar-status");

function sessionCalls(window: Window): string[] {
  const calls: string[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session") calls.push(request.postDataJSON()?.call);
  });
  return calls;
}

async function mark(window: Window, bar: number, label: string) {
  await window.goTo(bar);
  expect(await window.text()).toMatch(new RegExp(`^Bar ${bar}, `));
  await button(window, "Section marker").click();
  const dialog = window.page.getByRole("dialog", { name: "Section", exact: true });
  await dialog.getByRole("textbox", { name: "Name", exact: true }).fill(label);
  const [response] = await Promise.all([
    window.page.waitForResponse(
      (reply) => new URL(reply.url()).pathname === "/session" && reply.request().postDataJSON()?.call === "submit",
    ),
    dialog.getByRole("button", { name: "OK", exact: true }).click(),
  ]);
  const { ok } = (await response.json()) as { ok?: Submitted };
  expect(ok?.page.score.measures.find(({ number }) => number === bar)?.section).toBe(label);
  await window.settle();
}

test("adjacent written sections move the caret across sheet windows", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  try {
    await window.choose("guitarDuo");
    await mark(window, 1, "Start");
    await mark(window, 5, "Part");
    await mark(window, 17, "Part");
    await window.goTo(5);
    expect(await window.text()).toMatch(/^Bar 5, beat 1, /);
    await window.goTo(1);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, /);

    const [track] = await Promise.all([
      window.page.waitForResponse(
        (reply) => new URL(reply.url()).pathname === "/session" && reply.request().postDataJSON()?.call === "read",
      ),
      button(window, "Go to track 2 bar 1").click(),
    ]);
    const active = ((await track.json()) as { ok: Page }).ok.staff;
    await window.settle();
    await window.togglePane("Global view");
    expect(await globalView(window).count()).toBe(0);
    await sheet(window).focus();

    const calls = sessionCalls(window);
    await window.press(previous);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, /);
    await window.press(next);
    expect(await window.text()).toMatch(/^Bar 5, beat 1, /);
    expect(calls).toEqual([]);

    const [shift] = await Promise.all([
      window.page.waitForResponse(
        (reply) => new URL(reply.url()).pathname === "/session" && reply.request().postDataJSON()?.call === "read",
      ),
      window.press(next),
    ]);
    const arrived = ((await shift.json()) as { ok: Page }).ok;
    expect(arrived.staff).toBe(active);
    expect(arrived.score.measures[0]?.number).toBe(5);
    expect(await window.text()).toMatch(/^Bar 17, beat 1, /);
    await window.press(next);
    expect(await window.text()).toMatch(/^Bar 17, beat 1, /);
    await window.press(previous);
    expect(await window.text()).toMatch(/^Bar 5, beat 1, /);
    expect(calls).toEqual(["overview", "read"]);
    expect(await globalView(window).count()).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("marked headers select a section and ordinary header clicks keep their range behavior", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  try {
    await window.choose("guitarDuo");
    await mark(window, 1, "Opening");
    await mark(window, 5, "Part");
    await mark(window, 17, "Part");
    await window.goTo(1);
    const caret = await window.text();
    const header = (bar: number) => button(window, `Select bar ${bar} on all tracks`);
    const calls = sessionCalls(window);

    await header(1).click();
    await window.settle();
    expect(await barStatus(window).innerText()).toContain("Selected bar 1");
    await header(3).click({ modifiers: ["Shift"] });
    await window.settle();
    expect(await barStatus(window).innerText()).toContain("Selected bars 1–3");
    await header(4).dblclick();
    await window.settle();
    expect(await barStatus(window).innerText()).toContain("Selected bar 4");

    await header(1).dblclick();
    await window.settle();
    expect(await barStatus(window).innerText()).toContain("Selected bars 1–4");
    expect(await header(4).getAttribute("aria-pressed")).toBe("true");
    expect(await header(5).getAttribute("aria-pressed")).toBe("false");
    expect(calls).toEqual([]);
    await header(5).dblclick();
    await window.settle();
    expect(await barStatus(window).innerText()).toContain("Selected bars 5–16");
    expect(await header(16).getAttribute("aria-pressed")).toBe("true");
    expect(await window.text()).toBe(caret);
    expect(calls).toEqual(["overview", "read"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("an offscreen range end is checked without moving the caret, and an oversized section is refused", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  try {
    await window.choose("longGuitar");
    await mark(window, 1, "Opening");
    await mark(window, 239, "Closing");
    const header = (bar: number) => button(window, `Select bar ${bar}`);
    const calls = sessionCalls(window);
    const caret = await window.text();

    expect(await header(256).count()).toBe(0);
    await header(239).dblclick();
    await window.settle();
    expect(await barStatus(window).innerText()).toContain("Selected bars 239–256");
    expect(await header(256).count()).toBe(0);
    expect(await window.text()).toBe(caret);
    expect(calls).toEqual(["overview", "read"]);

    await window.goTo(1);
    calls.length = 0;
    await header(1).dblclick();
    await window.settle();
    expect(await barStatus(window).innerText()).toContain("Select up to 64 bars.");
    expect(await barStatus(window).innerText()).not.toContain("Selected bars 1–64");
    expect(await window.text()).toMatch(/^Bar 1, beat 1, /);
    expect(calls).toEqual(["overview", "read", "read", "read", "read"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("duration checking waits for an offscreen section jump to finish", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page } = window;
  let release = () => {};
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  try {
    await window.choose("guitarDuo");
    await window.togglePane("Global view");
    await mark(window, 17, "Bridge");
    await window.goTo(1);
    await sheet(window).focus();
    const check = page.getByRole("dialog", { name: "Check Bar Duration" });
    await page.route("**/session", async (route) => {
      if (route.request().postDataJSON().call === "overview") await wait;
      await route.continue();
    });
    const requested = page.waitForRequest((r) => r.url().endsWith("/session") && r.postDataJSON().call === "overview");
    const calls = sessionCalls(window);
    await page.keyboard.press(next);
    await requested;
    await page.keyboard.press("F4");
    const opened = await check.isVisible();
    release();
    await window.settle();
    expect(opened).toBe(false);
    expect(calls).toEqual(["overview", "read"]);
    expect(await window.text()).toMatch(/^Bar 17, beat 1,/);
    await window.press("F4");
    expect(await check.isVisible()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await page.close();
  }
});
