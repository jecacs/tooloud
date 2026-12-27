import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Action, Page, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-technique-keys-"));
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

const button = (window: Window, name: string) => window.page.getByRole("button", { name, exact: true });
const sheet = (window: Window) => window.page.getByRole("application", { name: "Score", exact: true });

function tones(page: Page, track = 0) {
  const measure = page.score.measures.find(({ number }) => number === 1)?.measure;
  return page.score.parts[track]?.staves[0]?.bars
    .find((bar) => bar.measure === measure)
    ?.voices.flatMap(({ cells }) => cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])));
}

function watchSubmissions(window: Window) {
  const actions: Action[] = [];
  const replies: Promise<{ ok?: Submitted }>[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const data = request.postDataJSON();
    if (data?.call === "submit") actions.push(data.intent.action);
  });
  window.page.on("response", (response) => {
    if (new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "submit") {
      replies.push(response.json());
    }
  });
  return { actions, replies };
}

test("I sets and clears Let ring once on the selected first note at 125%", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  try {
    const { page } = window;
    const [opened] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "open",
      ),
      window.choose("guitarDuo"),
    ]);
    const { ok: start } = (await opened.json()) as { ok: Page };
    const first = tones(start)?.[0];
    if (!first) throw new Error("Missing first Guitar duo tone.");

    await button(window, "Larger").click();
    await window.settle();
    expect(await window.size()).toBe("125 %");
    await sheet(window).focus();
    const ring = button(window, "Let ring");
    await expect.poll(() => ring.isEnabled()).toBe(true);
    expect(await ring.getAttribute("aria-pressed")).toBe("false");
    const selection = await window.text();
    const { actions, replies } = watchSubmissions(window);

    await page.keyboard.down("i");
    await window.settle();
    expect(await ring.getAttribute("aria-pressed")).toBe("true");
    const set = { do: "setLetRing", note: first.note, enabled: true };
    expect(actions).toEqual([{ do: "edit", edits: [set] }]);
    expect(replies).toHaveLength(1);
    expect(await replies[0]).toMatchObject({ ok: { reply: { result: "done" } } });
    expect(await window.hasFocus()).toBe(true);
    expect(await window.text()).toContain(`string ${first.stop?.string} fret ${first.stop?.fret}`);

    await page.keyboard.down("i");
    await window.settle();
    expect(await ring.getAttribute("aria-pressed")).toBe("true");
    expect(actions).toHaveLength(1);
    await page.keyboard.up("i");

    await window.press("x");
    expect(await button(window, "Dead note").getAttribute("aria-pressed")).toBe("false");
    expect(actions).toHaveLength(1);

    await window.press("i");
    expect(await ring.getAttribute("aria-pressed")).toBe("false");
    expect(actions).toEqual([
      { do: "edit", edits: [set] },
      { do: "edit", edits: [{ ...set, enabled: false }] },
    ]);
    expect(replies).toHaveLength(2);
    expect(await replies[1]).toMatchObject({ ok: { reply: { result: "done" } } });
    expect(await window.hasFocus()).toBe(true);
    expect(await window.text()).toBe(selection);
    await window.change(window.shortcuts.undo);
    expect(await ring.getAttribute("aria-pressed")).toBe("true");
    await window.change(window.shortcuts.redo);
    expect(await ring.getAttribute("aria-pressed")).toBe("false");
    expect(actions.slice(2)).toEqual([{ do: "undo" }, { do: "redo" }]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test.each(["staff", "TAB"])("both technique keys edit only the chosen chord member on %s", async (view) => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    await window.change("3");
    const chord = await window.change("ArrowDown", "4");
    const [high, low] = tones(chord.page) ?? [];
    if (!high || !low) throw new Error("Missing two-tone guitar chord.");
    expect(high.stop).toEqual({ string: 1, fret: 3 });
    expect(low.stop).toEqual({ string: 2, fret: 4 });

    const point = view === "staff" ? await window.headOf("4") : (await window.frets()).find(({ text }) => text === "4");
    await window.click(point);
    const selection = await window.text();
    expect(selection).toContain("string 2 fret 4");
    expect(await window.boxes("selection")).toHaveLength(2);
    const dead = button(window, "Dead note");
    const ring = button(window, "Let ring");
    expect(await dead.getAttribute("title")).toBe("Dead note (X)");
    expect(await ring.getAttribute("title")).toBe("Let ring (I)");
    const { actions } = watchSubmissions(window);

    await window.press("Shift+x", "Alt+i");
    await window.page.getByLabel("Bar", { exact: true }).press("x");
    await sheet(window).focus();
    await sheet(window).evaluate((element) => {
      element.addEventListener("keydown", (event) => event.preventDefault(), { once: true });
    });
    await window.press("i");
    expect(actions).toEqual([]);

    const struck = await window.change("x");
    expect(struck.reply.result).toBe("done");
    expect(await dead.getAttribute("aria-pressed")).toBe("true");
    expect(tones(struck.page)?.map(({ note, articulation }) => [note, articulation])).toEqual([
      [high.note, undefined],
      [low.note, "dead"],
    ]);
    await window.press("i");
    expect(actions).toHaveLength(1);
    await window.change("x");
    expect(await dead.getAttribute("aria-pressed")).toBe("false");
    expect(await window.text()).toBe(selection);

    const ringing = await window.change("i");
    expect(ringing.reply.result).toBe("done");
    expect(await ring.getAttribute("aria-pressed")).toBe("true");
    expect(tones(ringing.page)?.map(({ note, letRing }) => [note, letRing])).toEqual([
      [high.note, undefined],
      [low.note, true],
    ]);
    await window.change("i");
    expect(await ring.getAttribute("aria-pressed")).toBe("false");
    expect(await window.hasFocus()).toBe(true);
    expect(await window.text()).toBe(selection);

    const deadEdit = { do: "setArticulation", articulation: "dead", note: low.note };
    const ringEdit = { do: "setLetRing", note: low.note };
    expect(actions).toEqual([
      { do: "edit", edits: [{ ...deadEdit, enabled: true }] },
      { do: "edit", edits: [{ ...deadEdit, enabled: false }] },
      { do: "edit", edits: [{ ...ringEdit, enabled: true }] },
      { do: "edit", edits: [{ ...ringEdit, enabled: false }] },
    ]);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("technique keys leave an empty stop, rest, pending digit, range and pitched part untouched", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    const { actions } = watchSubmissions(window);
    const blocked = async () => {
      const before = await window.text();
      const count = actions.length;
      await window.press("x", "i");
      expect(await window.text()).toBe(before);
      expect(actions).toHaveLength(count);
    };
    expect(await window.text()).toContain("empty");
    await blocked();
    await window.change("r");
    expect(await window.text()).toContain("rest");
    await blocked();

    await window.press("ArrowRight", "3", "1");
    expect(await button(window, "Let ring").isDisabled()).toBe(true);
    await blocked();
    await window.press("Escape", window.shortcuts.selectAllBars);
    expect(await button(window, "Let ring").isDisabled()).toBe(true);
    await blocked();

    await window.choose("piano");
    await sheet(window).focus();
    expect(await button(window, "Dead note").isDisabled()).toBe(true);
    await blocked();
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("technique keys require the selected tone to be visible and uncovered", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    await window.choose("guitarDuo");
    await sheet(window).focus();
    await window.press(window.shortcuts.zoomIn);
    const ring = button(window, "Let ring");
    await expect.poll(() => ring.isEnabled()).toBe(true);
    const { page } = window;
    const { actions } = watchSubmissions(window);
    const scrollTop = await sheet(window).evaluate((element) => {
      const original = element.scrollTop;
      element.scrollTop = element.scrollHeight;
      return original;
    });
    await window.settle();
    expect((await window.frets())[0]?.y).toBeLessThan((await window.sheetClient()).y);
    await window.press("i", "x", "Shift+p");
    expect(actions).toEqual([]);

    await sheet(window).evaluate((element, top) => {
      element.scrollTop = top;
    }, scrollTop);
    await window.settle();
    const [fret] = await window.frets();
    if (!fret) throw new Error("Missing selected fret.");
    await page.evaluate(({ x, y }) => {
      const cover = document.createElement("div");
      cover.id = "test-cover";
      Object.assign(cover.style, {
        position: "fixed",
        inset: `${y - 24}px auto auto ${x - 24}px`,
        width: "48px",
        height: "48px",
        zIndex: "99",
      });
      document.body.append(cover);
    }, fret);
    expect(await window.hasFocus()).toBe(true);
    await window.press("i", "x", "Shift+p");
    expect(actions).toEqual([]);
    await page.locator("#test-cover").evaluate((cover) => cover.remove());
    const set = await window.change("i");
    expect(set.reply.result).toBe("done");
    expect(await ring.getAttribute("aria-pressed")).toBe("true");
    expect(actions).toHaveLength(1);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test.each([
  ["x", "Dead note"],
  ["i", "Let ring"],
  ["Shift+p", "Palm mute"],
])("%s waits until the playback notice leaves the selected tone", async (key, label) => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    await window.change("3");
    const [, tab] = await window.boxes("selection");
    if (!tab) throw new Error("Missing selected fret.");
    const client = await window.sheetClient();
    expect(tab.x).toBeGreaterThan(client.x);
    expect(tab.y).toBeGreaterThan(client.y);
    expect(tab.x + tab.width).toBeLessThan(client.x + client.width);
    expect(tab.y + tab.height).toBeLessThan(client.y + client.height);
    const point = { x: tab.x + tab.width / 2, y: tab.y + tab.height / 2 };
    const target = button(window, label);
    await expect.poll(() => target.isEnabled()).toBe(true);

    // Position the production status styles over the tone without starting preview.
    await sheet(window).evaluate((sheet, { x, y }) => {
      const notice = document.createElement("div");
      notice.className = "follow-notice";
      const status = document.createElement("span");
      status.setAttribute("role", "status");
      status.textContent = "The playback page did not arrive.";
      status.style.position = "fixed";
      status.style.left = `${x - 24}px`;
      status.style.top = `${y - 10}px`;
      notice.append(status);
      sheet.prepend(notice);
    }, point);
    const status = sheet(window).locator(".follow-notice > [role=status]");
    const coverage = await status.evaluate((element, { x, y }) => {
      const box = element.getBoundingClientRect();
      const style = getComputedStyle(element);
      return {
        coversTone: x > box.left && x < box.right && y > box.top && y < box.bottom,
        opaque: style.backgroundColor.startsWith("rgb("),
        pointerEvents: style.pointerEvents,
        hitsDrawing: Boolean(document.elementFromPoint(x, y)?.closest(".drawing")),
      };
    }, point);
    expect(coverage).toEqual({ coversTone: true, opaque: true, pointerEvents: "none", hitsDrawing: true });

    const { actions } = watchSubmissions(window);
    await window.press(key);
    expect(actions).toEqual([]);
    expect(await target.getAttribute("aria-pressed")).toBe("false");

    await status.evaluate((element, x) => {
      if (element instanceof HTMLElement) element.style.left = `${x + 180}px`;
    }, point.x);
    expect(await status.count()).toBe(1);
    const set = await window.change(key);
    expect(set.reply.result).toBe("done");
    expect(await target.getAttribute("aria-pressed")).toBe("true");

    await status.evaluate((element) => element.parentElement?.remove());
    const cleared = await window.change(key);
    expect(cleared.reply.result).toBe("done");
    expect(await target.getAttribute("aria-pressed")).toBe("false");
    expect(await window.hasFocus()).toBe(true);
    expect(actions).toHaveLength(2);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("an older drawing cannot admit either key after a fret change", async () => {
  const window = await desk.open({ width: 1280, height: 800, path: "test/chrome/slow.html" });
  try {
    const finish = async (index: number) => {
      await window.page.waitForFunction((index) => globalThis.window.layouts.length > index, index);
      await window.page.evaluate((index) => {
        const completed = globalThis.window.layouts[index];
        if (!completed) throw new Error(`Missing drawing ${index}`);
        completed();
      }, index);
      await window.settle();
    };
    await finish(0);
    await window.change("3");
    await finish(1);
    const changed = await window.change("5");
    expect((await window.frets()).map(({ text }) => text)).toEqual(["3"]);
    const { actions } = watchSubmissions(window);
    await window.press("x", "i");
    expect(actions).toEqual([]);
    await finish(2);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["5"]);

    const dead = await window.change("x");
    expect(dead.reply.result).toBe("done");
    expect(tones(dead.page)?.[0]).toMatchObject({
      note: tones(changed.page)?.[0]?.note,
      stop: { string: 1, fret: 5 },
      articulation: "dead",
    });
    expect(actions).toHaveLength(1);
    await finish(3);
    expect(await button(window, "Dead note").getAttribute("aria-pressed")).toBe("true");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("passage commands require visible ink in the active view, including a one-beat range", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page, shortcuts } = window;
  try {
    const frets = async () => (await window.frets()).map(({ text }) => text);
    const first = await window.change("3");
    expect(first.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(first.page.stops[first.page.caret]).toMatchObject({ number: 1, onset: "0" });
    expect(tones(first.page)?.map(({ stop }) => stop)).toEqual([{ string: 1, fret: 3 }]);
    await expect.poll(frets).toEqual(["3"]);
    await window.press("ArrowRight");
    expect(await window.text()).toMatch(/^Bar 1, beat 2, string 1:/);
    const second = await window.change("5");
    expect(second.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(second.page.stops[second.page.caret]).toMatchObject({ number: 1, onset: "1" });
    expect(tones(second.page)?.map(({ stop }) => stop)).toEqual([
      { string: 1, fret: 3 },
      { string: 1, fret: 5 },
    ]);
    await expect.poll(frets).toEqual(["3", "5"]);
    await window.press("ArrowLeft");
    expect(await window.hasFocus()).toBe(true);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, string 1:/);
    expect(await window.caretInSight()).toBe(true);

    const scope = page.getByRole("status", { name: "Beat selection scope", exact: true });
    await window.press("Shift+ArrowRight");
    expect(await scope.innerText()).toContain("Selected beats 1.1–1.2");
    await window.press("Shift+ArrowLeft");
    expect(await scope.innerText()).toContain("Selected beat 1.1");
    const selection = page.locator('.beat-selection[data-view="tab"]');
    await selection.waitFor();
    await page.locator('.beat-selection[data-view="staff"]').waitFor();
    const { actions } = watchSubmissions(window);
    const cover = async (target: string, inside = false) => {
      await page.locator(target).evaluate((element, inside) => {
        const box = element.getBoundingClientRect();
        const panel = document.createElement("div");
        panel.id = "passage-cover";
        Object.assign(panel.style, {
          position: "fixed",
          left: `${box.x - 1}px`,
          top: `${box.y - 1}px`,
          width: `${box.width + 2}px`,
          height: `${box.height + 2}px`,
          background: "black",
          zIndex: "99",
        });
        (inside ? element.closest(".sheet") : document.body)?.append(panel);
      }, inside);
    };
    const panel = page.locator("#passage-cover");
    await cover('.beat-selection[data-view="tab"]');
    await window.press("Delete", "i", "Shift+p");
    expect(actions).toEqual([]);
    expect(await selection.count()).toBe(1);
    await panel.evaluate((node) => node.remove());

    const palm = button(window, "Palm mute");
    const edit = button(window, "Edit");
    await expect.poll(() => palm.isEnabled()).toBe(true);
    await edit.click();
    const clear = page.getByRole("menuitem", { name: "Clear contents", exact: true });
    await clear.waitFor();
    await cover('.beat-selection[data-view="tab"]', true);
    const hits = () =>
      selection.evaluate((element) => {
        const { left, right, y, height } = element.getBoundingClientRect();
        return [(left + right) / 2, right - 1].map(
          (x) => document.elementFromPoint(x, y + height / 2)?.id === "passage-cover",
        );
      });
    expect(await hits()).toEqual([true, true]);
    await clear.click();
    await window.settle();
    expect(actions).toEqual([]);
    await palm.evaluate((element) => (element as HTMLButtonElement).click());
    await sheet(window).focus();
    await window.press("Delete", "Shift+p");
    expect(actions).toEqual([]);
    expect(await selection.count()).toBe(1);

    // Keep an opaque cover over the center and uncover only a narrow edge.
    await panel.evaluate((node) => {
      if (node instanceof HTMLElement) node.style.width = `${node.getBoundingClientRect().width - 3}px`;
    });
    expect(await hits()).toEqual([true, false]);
    const copy = shortcuts.undo.startsWith("Meta") ? "Meta+c" : "Control+c";
    const copied = await window.change(copy);
    expect(copied.reply.result).toBe("done");
    expect(copied.beatClipboard?.count).toBe(1);
    await panel.evaluate((node) => node.remove());
    expect(await hits()).toEqual([false, false]);
    expect((await window.change(copy)).beatClipboard?.count).toBe(1);
    await window.press("Escape", "ArrowRight");
    await cover(".caret");
    await window.press(shortcuts.undo.startsWith("Meta") ? "Meta+x" : "Control+x", shortcuts.pasteBars);
    expect(actions).toHaveLength(2);
    expect(await page.getByRole("dialog").count()).toBe(0);
    await panel.evaluate((node) => node.remove());
    await window.press(shortcuts.pasteBars);
    await page.getByRole("dialog", { name: "Replace selected beats?" }).waitFor();
    expect(actions).toHaveLength(3);
    await cover(".caret", true);
    await page.getByRole("button", { name: "Replace contents", exact: true }).click();
    await window.settle();
    expect(actions).toHaveLength(3);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["3", "5"]);
    await panel.evaluate((node) => node.remove());
    await sheet(window).focus();
    await window.press(shortcuts.pasteBars);
    await page.getByRole("dialog", { name: "Replace selected beats?" }).waitFor();
    const drawing = await page.locator(".drawing > div").elementHandle();
    if (!drawing) throw new Error("Missing drawing during the replacement question.");
    await page.setViewportSize({ width: 1400, height: 900 });
    await expect.poll(() => drawing.evaluate((node) => node.isConnected)).toBe(false);
    await page.getByRole("button", { name: "Replace contents", exact: true }).click();
    await window.settle();
    expect(actions).toHaveLength(5);
    expect(actions.at(-1)).toMatchObject({ do: "beats", passage: { command: "paste", replace: true } });
    expect((await window.frets()).map(({ text }) => text)).toEqual(["3", "3"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
