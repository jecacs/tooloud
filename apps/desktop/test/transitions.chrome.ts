import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type {
  ImportAccepted,
  ImportStatus,
  Page,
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
  library = await mkdtemp(join(tmpdir(), "too-loud-transitions-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  desk = await Desk.start();
});

afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (priorLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = priorLibrary;
    if (library) await rm(library, { force: true, recursive: true });
  }
});

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const marks = (window: Window) => window.page.locator(".drawing svg g[data-transition]");
function tones(page: Page, bar = 1) {
  const measure = page.score.measures.find(({ number }) => number === bar)?.measure;
  return (
    page.score.parts[0]?.staves[0]?.bars
      .find((bar) => bar.measure === measure)
      ?.voices[0]?.cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])) ?? []
  );
}

async function answer<T>(window: Window, call: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (!["/session", "/session/import"].includes(new URL(response.url()).pathname)) return false;
      const request = response.request().postDataJSON();
      return request?.call === call && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  await window.settle();
  return result.ok;
}

async function apply(window: Window, label: string, keyboard = false) {
  const control = button(window, label);
  const result = await answer<Submitted>(window, "submit", () => (keyboard ? control.press("Space") : control.click()));
  expect(result.reply.result).toBe("done");
  expect(await window.hasFocus()).toBe(true);
  return result.page;
}

async function save(window: Window) {
  const saved = await answer<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
  if (saved.kind !== "saved") throw new Error("Missing saved project.");
  return saved;
}

async function checkDrawing(window: Window, kind: string, direction: string) {
  const linked = marks(window).and(window.page.locator(`[data-transition="${kind}"][data-direction="${direction}"]`));
  await expect.poll(() => linked.count()).toBe(2);
  const signatures = [];
  for (const view of ["staff", "tab"]) {
    const group = linked.and(window.page.locator(`[data-view="${view}"]`));
    const mark = await group.evaluate((element) => {
      const path = element.querySelector("path");
      if (!(path instanceof SVGPathElement)) throw new Error("Missing path.");
      const box = path.getBoundingClientRect();
      return {
        shape: path.getAttribute("d"),
        width: box.width,
        height: box.height,
        interactive: getComputedStyle(path).pointerEvents,
        label: element.querySelector("text")?.textContent,
      };
    });
    expect(mark.width).toBeGreaterThan(0);
    expect(mark.height).toBeGreaterThan(0);
    expect(mark.interactive).toBe("none");
    expect(mark.label).toBe(kind === "hammerOn" ? "H" : kind === "pullOff" ? "P" : undefined);
    signatures.push(mark.shape);
  }
  expect(new Set(signatures).size).toBe(2);
  return signatures;
}

test("draws the selected pair in both views and keeps independent endpoints through copy, Save and Restore", async () => {
  let window = await desk.open({ width: 1440, height: 900 });
  try {
    await window.change("0");
    await window.change("ArrowDown", "5", "Enter");
    await window.press("ArrowUp", "ArrowRight");
    const initial = await window.change("3");
    const original = tones(initial.page);
    const from = original.find(({ stop }) => stop?.string === 1 && stop.fret === 0);
    const sibling = original.find(({ stop }) => stop?.string === 2);
    const to = original.find(({ stop }) => stop?.string === 1 && stop.fret === 3);
    if (!from || !sibling || !to) throw new Error("Missing the pair and its unison sibling.");
    expect(from.midi).toBe(sibling.midi);

    await window.click((await window.frets()).find(({ text }) => text === "3"));
    expect(await button(window, "Shift slide").isDisabled()).toBe(true);
    await window.click((await window.frets()).find(({ text }) => text === "5"));
    expect(await button(window, "Shift slide").isDisabled()).toBe(true);
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    expect(await button(window, "Pull-off").isDisabled()).toBe(true);
    const shift = await apply(window, "Shift slide");
    expect(tones(shift)).toMatchObject([
      { note: from.note, transitionTo: { note: to.note, kind: "shiftSlide" } },
      sibling,
      { note: to.note, transitionFrom: { note: from.note, kind: "shiftSlide" } },
    ]);
    expect(tones(shift).find(({ note }) => note === sibling.note)).toEqual(sibling);
    const shiftPaths = await checkDrawing(window, "shiftSlide", "up");
    for (const [view, ink] of [
      ["staff", await window.heads()],
      ["tab", await window.frets()],
    ] as const) {
      const first = ink[0];
      const last = ink.at(-1);
      const mark = await marks(window)
        .and(window.page.locator(`[data-view="${view}"]`))
        .locator("path")
        .boundingBox();
      if (!mark || !first || !last) throw new Error(`Missing linked ${view} geometry.`);
      expect(mark.x + 1).toBeGreaterThanOrEqual(first.x);
      expect(mark.x + mark.width).toBeLessThan(last.x);
      expect(mark.x + mark.width / 2).toBeGreaterThan(first.x);
    }
    const inspector = window.page.getByRole("complementary", { name: "Inspector" });
    expect(await inspector.getByText("Glide and pick again", { exact: true }).isVisible()).toBe(true);

    const heads = await window.heads();
    const chord = heads.slice(0, 2);
    const eligible = [];
    for (const head of chord) {
      await window.click(head);
      if (await button(window, "Legato slide").isEnabled()) eligible.push(head);
    }
    expect(eligible).toHaveLength(1);
    await window.click(eligible[0]);
    await apply(window, "Legato slide");
    const legatoPaths = await checkDrawing(window, "legatoSlide", "up");
    expect(legatoPaths).not.toEqual(shiftPaths);
    expect(await inspector.getByText("Glide without picking again", { exact: true }).isVisible()).toBe(true);
    const first = await save(window);

    await window.press(window.shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    expect(await checkDrawing(window, "legatoSlide", "up")).not.toEqual(legatoPaths);
    const zoomed = await window.frets();
    await window.click(zoomed.find(({ text }) => text === "0"));
    await apply(window, "Hammer-on", true);
    expect(await inspector.getByText("Step up without picking again", { exact: true }).isVisible()).toBe(true);
    await checkDrawing(window, "hammerOn", "up");
    expect(await button(window, "Hammer-on").getAttribute("aria-pressed")).toBe("true");
    await apply(window, "Hammer-on");
    expect(await marks(window).count()).toBe(0);
    await window.change(window.shortcuts.undo);
    await checkDrawing(window, "hammerOn", "up");
    const second = await save(window);

    const firstBar = button(window, "Select bar 1");
    if (!(await firstBar.isVisible())) await window.togglePane("Global view");
    await firstBar.click();
    await window.settle();
    expect(await button(window, "Shift slide").isDisabled()).toBe(true);
    const { page: beforePaste } = await window.change(window.shortcuts.copyBars);
    expect(beforePaste.clipboard?.count).toBe(1);
    const previous = tones(beforePaste);
    expect(previous.find(({ transitionTo }) => transitionTo)?.transitionTo?.kind).toBe("hammerOn");
    const { page: pasted } = await window.change(window.shortcuts.pasteBefore);
    const copied = tones(pasted);
    const copiedSource = copied.find((tone) => tone.transitionTo);
    const copiedTarget = copied.find((tone) => tone.transitionFrom);
    if (!copiedSource || !copiedTarget) throw new Error("Missing copied pair.");
    expect(copiedSource.transitionTo).toEqual({ note: copiedTarget.note, kind: "hammerOn" });
    expect(copiedTarget.transitionFrom).toEqual({ note: copiedSource.note, kind: "hammerOn" });
    expect(copied.map(({ note }) => note).every((note) => !previous.some((tone) => tone.note === note))).toBe(true);
    expect(tones(pasted, 2)).toEqual(previous);
    await window.change(window.shortcuts.undo);

    await button(window, /^Project library,/u).click();
    await answer<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");
    await window.page.close();
    window = await desk.open({ width: 1440, height: 900 });
    await button(window, "Project library, Unsaved score").click();
    const reopened = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, `Open Project ${first.project.id}`).click(),
      "open",
    );
    if (reopened.kind !== "opened") throw new Error("Missing fresh reopen.");
    expect(reopened.page.canUndo).toBe(false);
    expect(reopened.page.score.session).not.toBe(initial.page.score.session);
    const freshSource = tones(reopened.page).find((tone) => tone.transitionTo);
    const freshTarget = tones(reopened.page).find((tone) => tone.transitionFrom);
    expect(freshSource?.note).not.toBe(from.note);
    expect(freshSource?.transitionTo).toEqual({ note: freshTarget?.note, kind: "hammerOn" });
    expect(freshTarget?.transitionFrom).toEqual({ note: freshSource?.note, kind: "hammerOn" });
    await checkDrawing(window, "hammerOn", "up");

    const libraryToggle = button(window, /^Project library,/u);
    if ((await libraryToggle.getAttribute("aria-expanded")) !== "true") await libraryToggle.click();
    await answer(window, "project", () => button(window, "Saved versions").click(), "listVersions");
    await window.page.getByRole("combobox", { name: "Before", exact: true }).selectOption(first.version);
    await window.page.getByRole("combobox", { name: "After", exact: true }).selectOption(second.version);
    const comparison = await answer<SavedVersionComparison>(
      window,
      "project",
      () => button(window, "Compare Saves").click(),
      "compareVersions",
    );
    expect(comparison).toMatchObject({
      scoreChanged: true,
      notes: { added: 0, removed: 0, changed: 0 },
      events: { added: 0, removed: 0, changed: 0 },
      transitions: {
        added: 0,
        removed: 0,
        changed: 1,
        omitted: 0,
        sample: [{ before: "legatoSlide", after: "hammerOn" }],
      },
    });
    const details = window.page.getByRole("table", { name: "Transitions detail" });
    expect(await details.getByText("Legato slide", { exact: true }).isVisible()).toBe(true);
    expect(await details.getByText("Hammer-on", { exact: true }).isVisible()).toBe(true);
    await button(window, "Restore Save 1…").click();
    const confirm = window.page.getByRole("dialog", { name: "Restore Save 1?" });
    const restored = await answer<RestoreVersionResult>(
      window,
      "project",
      () => confirm.getByRole("button", { name: "Restore Save", exact: true }).click(),
      "restoreVersion",
    );
    expect(restored.kind).toBe("restored");
    await checkDrawing(window, "legatoSlide", "up");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("edits a written barline in both views and keeps the link after reopening", async () => {
  let window = await desk.open({ width: 1440, height: 900 });
  try {
    await window.press("End");
    const source = await window.change("0");
    expect(await window.text()).toMatch(/^Bar 1, beat 4,/);
    await window.goTo(2);
    const written = await window.change("3");
    const [from] = tones(source.page);
    const [to] = tones(written.page, 2);
    if (!from || !to) throw new Error("Missing adjacent attacks.");
    expect(written.page.score.measures[0]?.actualLength).toBe("4");
    expect(tones(written.page)[0]?.transitionCandidate).toEqual({ note: to.note, ascending: true });
    expect(await button(window, "Hammer-on").isDisabled()).toBe(true);

    await window.click((await window.frets()).find(({ text }) => text === "0"));
    await expect.poll(() => button(window, "Hammer-on").isEnabled()).toBe(true);
    const marked = await apply(window, "Hammer-on");
    expect(tones(marked)[0]?.transitionTo).toEqual({ note: to.note, kind: "hammerOn" });
    expect(tones(marked, 2)[0]?.transitionFrom).toEqual({ note: from.note, kind: "hammerOn" });
    await checkDrawing(window, "hammerOn", "up");

    const [head] = await window.heads();
    await window.click(head);
    expect(await window.text()).toMatch(/^Bar 1, beat 4, at E5:/);
    const replaced = await apply(window, "Legato slide");
    expect(tones(replaced)[0]?.transitionTo?.kind).toBe("legatoSlide");
    await checkDrawing(window, "legatoSlide", "up");
    for (const [view, ink] of [
      ["staff", await window.heads()],
      ["tab", await window.frets()],
    ] as const) {
      const path = await marks(window)
        .and(window.page.locator(`[data-view="${view}"]`))
        .locator("path")
        .boundingBox();
      const [left, right] = ink;
      if (!path || !left || !right) throw new Error(`Missing the ${view} endpoints.`);
      expect(path.x).toBeGreaterThan(left.x);
      expect(path.x + path.width).toBeLessThan(right.x);
    }
    await apply(window, "Legato slide");
    await expect.poll(() => marks(window).count()).toBe(0);
    await window.change(window.shortcuts.undo);
    await checkDrawing(window, "legatoSlide", "up");
    const saved = await save(window);
    const libraryToggle = button(window, /^Project library,/u);
    if ((await libraryToggle.getAttribute("aria-expanded")) !== "true") await libraryToggle.click();
    await answer(window, "project", () => button(window, "Close project…").click(), "closeProject");
    await window.page.close();

    window = await desk.open({ width: 1440, height: 900 });
    await button(window, "Project library, Unsaved score").click();
    const opened = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, `Open Project ${saved.project.id}`).click(),
      "open",
    );
    if (opened.kind !== "opened") throw new Error("Missing reopened score.");
    const [freshFrom] = tones(opened.page);
    const [freshTo] = tones(opened.page, 2);
    expect(freshFrom?.note).not.toBe(from.note);
    expect(freshFrom?.transitionTo).toEqual({ note: freshTo?.note, kind: "legatoSlide" });
    expect(freshTo?.transitionFrom).toEqual({ note: freshFrom?.note, kind: "legatoSlide" });
    await checkDrawing(window, "legatoSlide", "up");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("an anchored source can set and clear a clipped link while its other lane cannot", async () => {
  const window = await desk.open({ width: 1440, height: 1050 });
  const sourceFret = async () => window.click((await window.frets()).find(({ text }) => text === "7"));
  try {
    await window.choose("guitarDuo");
    await window.goTo(16);
    await window.press("End");
    const source = await window.change("7");
    expect(await window.text()).toMatch(/^Bar 16, beat 4,/);
    await window.goTo(17);
    const destination = await window.change("9");
    const [from] = tones(source.page, 16);
    const [to] = tones(destination.page, 17);
    if (!from || !to) throw new Error("Missing the window-spanning pair.");
    await window.goTo(1);
    await window.goTo(16);
    await sourceFret();
    await expect.poll(() => button(window, "Hammer-on").isEnabled()).toBe(true);
    const marked = await apply(window, "Hammer-on");
    expect(marked.score.measures.at(-1)?.number).toBe(16);
    expect(tones(marked, 16)[0]).toMatchObject({
      transitionCandidate: { note: to.note, ascending: true, clipped: true },
      transitionTo: { note: to.note, kind: "hammerOn", ascending: true },
    });
    const clipped = () => marks(window).and(window.page.locator('[data-continuation="outgoing"]'));
    await expect.poll(() => clipped().count()).toBe(2);
    expect(await marks(window).count()).toBe(2);
    expect(
      await clipped().evaluateAll((groups) =>
        groups.every((group) => {
          const path = group.querySelector("path");
          return (
            path instanceof SVGPathElement &&
            path.getTotalLength() > 0 &&
            getComputedStyle(path).pointerEvents === "none"
          );
        }),
      ),
    ).toBe(true);

    const inspector = window.page.getByRole("tabpanel", { name: "Track", exact: true });
    const selectTrack = (number: number) =>
      answer<Page>(window, "read", () =>
        inspector.getByRole("button", { name: `Select track ${number}`, exact: true }).click(),
      );
    await selectTrack(2);
    expect(await button(window, "Hammer-on").isDisabled()).toBe(true);
    expect(await marks(window).count()).toBe(0);
    await selectTrack(1);
    await sourceFret();
    await expect.poll(() => button(window, "Hammer-on").getAttribute("aria-pressed")).toBe("true");

    const cleared = await apply(window, "Hammer-on");
    expect(tones(cleared, 16)[0]?.transitionTo).toBeUndefined();
    await expect.poll(() => marks(window).count()).toBe(0);
    await window.change(window.shortcuts.undo);
    await expect.poll(() => clipped().count()).toBe(2);

    const wide = await answer<Page>(window, "read", () => window.goTo(17));
    expect(tones(wide, 16)[0]?.transitionTo).toEqual({ note: to.note, kind: "hammerOn" });
    expect(tones(wide, 17)[0]?.transitionFrom).toEqual({ note: from.note, kind: "hammerOn" });
    expect(await button(window, "Hammer-on").isDisabled()).toBe(true);

    await window.page.setViewportSize({ width: 940, height: 1100 });
    await window.settle();
    const incoming = () => marks(window).and(window.page.locator('[data-continuation="incoming"]'));
    for (let step = 0; step < 3 && (await incoming().count()) === 0; step++) {
      await window.press(window.shortcuts.zoomIn);
    }
    await expect.poll(() => incoming().count()).toBe(2);
    expect(await clipped().count()).toBe(2);
    for (const view of ["staff", "tab"]) {
      const byView = window.page.locator(`[data-view="${view}"]`);
      const before = await clipped().and(byView).locator("path").boundingBox();
      const after = await incoming().and(byView).locator("path").boundingBox();
      if (!before || !after) throw new Error(`Missing the wrapped ${view} link.`);
      expect(before.width).toBeGreaterThan(0);
      expect(after.width).toBeGreaterThan(0);
      expect(before.y + before.height).toBeLessThan(after.y);
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("uses the actual mixed-meter barline and restores the written transition", async () => {
  // Use the repository-owned guitar setup with a 3/4 source and a 2/4 destination.
  const seed = await readFile(new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url), "utf8");
  const header = seed.split('<measure number="1">')[0];
  const setup = seed.match(/<attributes>[\s\S]*?<\/attributes>/)?.[0].replace("<beats>4</beats>", "<beats>3</beats>");
  if (!header || !setup) throw new Error("Missing the guitar fixture setup.");
  const fret = (step: string, number: number, duration: number, base: string) =>
    `<note><pitch><step>${step}</step><octave>5</octave></pitch><duration>${duration}</duration><voice>1</voice><type>${base}</type>` +
    `<notations><technical><string>1</string><fret>${number}</fret></technical></notations></note>`;
  const rest = "<note><rest/><duration>1</duration><voice>1</voice><type>quarter</type></note>";
  const xml =
    `${header}<measure number="1">${setup}${rest.repeat(2)}${fret("E", 0, 1, "quarter")}</measure>` +
    `<measure number="2"><attributes><time><beats>2</beats><beat-type>4</beat-type></time></attributes>${fret("G", 3, 2, "half")}</measure>` +
    `<measure number="3">${rest}${fret("E", 0, 1, "quarter")}</measure></part></score-partwise>`;
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    const [chooser] = await Promise.all([
      window.page.waitForEvent("filechooser"),
      button(window, "Import score…").click(),
    ]);
    const ready = window.page.waitForResponse(
      async (response) =>
        new URL(response.url()).pathname === "/session/import" &&
        response.request().postDataJSON()?.call === "importStatus" &&
        ((await response.json()) as { ok?: ImportStatus }).ok?.state === "review",
    );
    await Promise.all([
      ready,
      chooser.setFiles({ name: "mixed-barline.musicxml", mimeType: "application/xml", buffer: Buffer.from(xml) }),
    ]);
    const imported = await answer<ImportAccepted>(window, "importAccept", () =>
      button(window, "Open imported score").click(),
    );
    if (!imported.page) throw new Error("Missing the imported guitar score.");
    expect(imported.page.score.measures.slice(0, 2)).toMatchObject([
      { meter: { beats: 3, unit: 4 }, actualLength: "3" },
      { meter: { beats: 2, unit: 4 } },
    ]);
    await window.click((await window.frets()).find(({ text }) => text === "3"));
    expect(await button(window, "Pull-off").isDisabled()).toBe(true);
    expect(await button(window, "Shift slide").isDisabled()).toBe(true);
    await window.click((await window.frets())[0]);
    expect(await window.text()).toMatch(/^Bar 1, beat 3,/);
    const joined = await apply(window, "Hammer-on");
    expect(tones(joined)[0]?.transitionTo).toEqual({ note: tones(joined, 2)[0]?.note, kind: "hammerOn" });
    await checkDrawing(window, "hammerOn", "up");
    const original = await save(window);
    await apply(window, "Hammer-on");
    await save(window);
    expect(await marks(window).count()).toBe(0);

    const libraryToggle = button(window, /^Project library,/u);
    if ((await libraryToggle.getAttribute("aria-expanded")) !== "true") await libraryToggle.click();
    await answer(window, "project", () => button(window, "Saved versions").click(), "listVersions");
    await window.page.getByRole("combobox", { name: "Before", exact: true }).selectOption(original.version);
    await button(window, "Restore Save 1…").click();
    const confirm = window.page.getByRole("dialog", { name: "Restore Save 1?" });
    const restored = await answer<RestoreVersionResult>(
      window,
      "project",
      () => confirm.getByRole("button", { name: "Restore Save", exact: true }).click(),
      "restoreVersion",
    );
    expect(restored.kind).toBe("restored");
    expect(tones(restored.page)[0]?.transitionTo?.kind).toBe("hammerOn");
    await checkDrawing(window, "hammerOn", "up");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("compact palette keeps descending techniques in keyboard order and retires a passive tab", async () => {
  const window = await desk.open({ width: 980, height: 720 });
  try {
    await window.change("3");
    await window.press("ArrowRight");
    const initial = await window.change("0");
    await window.click((await window.frets()).find(({ text }) => text === "3"));
    const palette = window.page.getByRole("complementary", { name: "Editing palette" });
    if (!(await palette.isVisible())) await button(window, "Editing palette").click();
    const group = palette.getByRole("group", { name: "Playing techniques" });
    const labels = ["Shift slide", "Legato slide", "Pull-off"];
    const controls = labels.map((name) => group.getByRole("button", { name, exact: true }));
    for (const control of controls) {
      await expect.poll(() => control.isEnabled()).toBe(true);
      const box = await control.boundingBox();
      expect(box?.width).toBeGreaterThanOrEqual(23);
      expect(box?.height).toBeGreaterThanOrEqual(24);
    }
    expect(await button(window, "Hammer-on").isDisabled()).toBe(true);
    await controls[0]?.focus();
    for (const control of controls.slice(1)) {
      await window.press("Tab");
      expect(await control.evaluate((element) => element === document.activeElement)).toBe(true);
    }
    for (const [label, kind] of [
      ["Shift slide", "shiftSlide"],
      ["Legato slide", "legatoSlide"],
      ["Pull-off", "pullOff"],
    ] as const) {
      await apply(window, label);
      await checkDrawing(window, kind, "down");
    }
    const opened = await answer<Page>(window, "open", () => button(window, "New score").click());
    expect(opened.score.session).not.toBe(initial.page.score.session);
    expect(await button(window, "Pull-off").isDisabled()).toBe(true);
    expect(await marks(window).count()).toBe(0);
    await window.page.locator(`[role="tab"][data-document="${initial.page.score.session}"]`).click();
    await window.settle();
    await checkDrawing(window, "pullOff", "down");
    expect(await button(window, "Pull-off").getAttribute("aria-pressed")).toBe("true");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("switches directly to eligible pairs on populated voices and tracks, then restores their independent marks", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const control = (voice: number) => button(window, `Voice ${voice}`);
  const inspector = window.page.getByRole("tabpanel", { name: "Track", exact: true });
  const selectTrack = async (track: number) => {
    const target = inspector.getByRole("button", { name: `Select track ${track}`, exact: true });
    const read = await answer<Page>(window, "read", () => target.click());
    await expect.poll(() => target.getAttribute("aria-pressed")).toBe("true");
    return read;
  };
  const selectVoice = async (voice: number) => {
    await control(voice).click();
    await expect.poll(() => control(voice).getAttribute("aria-current")).toBe("true");
    await window.settle();
  };
  const attacks = (page: Page, track: number, voice: number) =>
    page.score.parts[track - 1]?.staves[0]?.bars[0]?.voices
      .find((lane) => lane.voice === voice)
      ?.cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])) ?? [];
  try {
    await window.choose("guitarDuo");
    await selectTrack(2);
    await window.press("ArrowRight");
    await window.change("3");
    await window.press("Home");
    const openedVoice = await answer<Submitted>(window, "submit", () => control(2).click());
    expect(openedVoice.reply.result).toBe("done");
    await expect.poll(() => control(2).getAttribute("aria-current")).toBe("true");
    await window.press("Home", "ArrowDown");
    await window.change("3");
    await window.press("ArrowRight");
    await window.change("0");
    await window.press("Home");
    await expect.poll(() => button(window, "Pull-off").isEnabled()).toBe(true);
    const lower = await apply(window, "Pull-off");
    expect(attacks(lower, 2, 2)[0]?.transitionTo?.kind).toBe("pullOff");

    await selectVoice(1);
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    expect(await window.text()).toContain("string 1 fret 0");
    await expect.poll(() => button(window, "Hammer-on").isEnabled()).toBe(true);
    await selectTrack(1);
    expect(await button(window, "Hammer-on").isDisabled()).toBe(true);
    const selected = await selectTrack(2);
    expect(attacks(selected, 2, 1)[0]?.transitionCandidate?.ascending).toBe(true);
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    expect(await window.text()).toContain("string 1 fret 0");
    await expect.poll(() => button(window, "Hammer-on").isEnabled()).toBe(true);
    const marked = await apply(window, "Hammer-on");
    expect(attacks(marked, 2, 2)).toEqual(attacks(lower, 2, 2));
    expect(attacks(marked, 1, 1)).toEqual(attacks(lower, 1, 1));
    expect(attacks(marked, 2, 1)[0]?.transitionTo?.kind).toBe("hammerOn");
    const first = await save(window);

    await button(window, "Go to track 1 bar 1").click();
    await window.settle();
    expect(await button(window, "Hammer-on").isDisabled()).toBe(true);
    await button(window, "Go to track 2 bar 1").click();
    await window.settle();
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    await expect.poll(() => button(window, "Hammer-on").getAttribute("aria-pressed")).toBe("true");
    await selectVoice(2);
    await window.click((await window.frets()).find(({ text }) => text === "3"));
    expect(await window.text()).toContain("string 2 fret 3");
    await expect.poll(() => button(window, "Pull-off").isEnabled()).toBe(true);
    const cleared = await apply(window, "Pull-off");
    expect(attacks(cleared, 2, 2)[0]?.transitionTo).toBeUndefined();
    expect(attacks(cleared, 2, 1)).toEqual(attacks(marked, 2, 1));
    await save(window);
    await selectVoice(1);

    const libraryToggle = button(window, /^Project library,/u);
    if ((await libraryToggle.getAttribute("aria-expanded")) !== "true") await libraryToggle.click();
    await answer(window, "project", () => button(window, "Saved versions").click(), "listVersions");
    await window.page.getByRole("combobox", { name: "Before", exact: true }).selectOption(first.version);
    await button(window, "Restore Save 1…").click();
    const confirm = window.page.getByRole("dialog", { name: "Restore Save 1?" });
    const restored = await answer<RestoreVersionResult>(
      window,
      "project",
      () => confirm.getByRole("button", { name: "Restore Save", exact: true }).click(),
      "restoreVersion",
    );
    expect(attacks(restored.page, 2, 2)[0]?.transitionTo?.kind).toBe("pullOff");
    expect(attacks(restored.page, 2, 1)[0]?.transitionTo?.kind).toBe("hammerOn");
    if ((await libraryToggle.getAttribute("aria-expanded")) === "true") await libraryToggle.click();
    await selectVoice(2);
    await window.click((await window.frets()).find(({ text }) => text === "3"));
    expect(await window.text()).toContain("string 2 fret 3");
    await expect.poll(() => button(window, "Pull-off").getAttribute("aria-pressed")).toBe("true");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("the middle fret describes both sides of a phrase and clearing one leaves the other", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    await window.change("0");
    await window.press("ArrowRight");
    await window.change("3");
    await window.press("ArrowRight");
    await window.change("0");
    await window.press("Home");
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    await apply(window, "Hammer-on");
    await window.click((await window.frets()).find(({ text }) => text === "3"));
    await apply(window, "Pull-off");
    const inspector = window.page.getByRole("complementary", { name: "Inspector" });
    const incoming = inspector.getByText("Step up without picking again", { exact: true });
    const outgoing = inspector.getByText("Step down without picking again", { exact: true });
    expect(await incoming.isVisible()).toBe(true);
    expect(await outgoing.isVisible()).toBe(true);
    await apply(window, "Pull-off");
    expect(await incoming.isVisible()).toBe(true);
    expect(await outgoing.count()).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
