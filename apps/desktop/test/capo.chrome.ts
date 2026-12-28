import { randomUUID } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Locator } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";
import { deferred } from "./guitar-test.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-capo-"));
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

const button = (owner: Window["page"] | Locator, name: string | RegExp) =>
  owner.getByRole("button", { name, exact: true });
const focused = (control: Locator) => control.evaluate((element) => element === document.activeElement);

function capoControls(window: Window) {
  const { page } = window;
  const track = page.getByRole("tabpanel", { name: "Track", exact: true });
  const heading = page.getByRole("region", { name: "Score heading", exact: true });
  const dialog = page.getByRole("dialog", { name: "Capo", exact: true });
  return {
    track,
    heading,
    opener: button(track, "Edit capo"),
    dialog,
    fret: dialog.getByRole("textbox", { name: "Capo fret", exact: true }),
    lower: button(dialog, "Lower capo one fret"),
    raise: button(dialog, "Raise capo one fret"),
    preview: dialog.getByRole("status", { name: "Capo preview", exact: true }),
    relative: dialog.getByRole("status", { name: "Highest relative fret", exact: true }),
    keep: button(dialog, "Keep the Fingering"),
    adjust: button(dialog, "Adjust the Fingering"),
    cancel: button(dialog, "Cancel"),
    retry: button(dialog, "Check edit result"),
    choice: (index: number) => dialog.getByRole("combobox", { name: `Fingering ${index}`, exact: true }),
    feedback: dialog.getByRole("alert"),
    fact: (label: string) => track.getByText(label, { exact: true }).locator("..").locator("dd").innerText(),
  };
}

function firstNote(page: Page) {
  const cell = page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
  if (cell?.kind !== "notes" || !cell.notes[0]) throw new Error("Missing the first written note.");
  return cell.notes[0];
}

function setup(page: Page) {
  const instrument = page.score.parts[0]?.instrument;
  if (instrument?.kind !== "fretted") throw new Error("Missing the guitar setup.");
  return instrument;
}

async function call<T>(window: Window, name: "submit" | "project", run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === name && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  await window.settle();
  return { request: response.request().postDataJSON() as { intent: Intent }, value: result.ok };
}

const submit = (window: Window, control: Locator) => call<Submitted>(window, "submit", () => control.click());

function watchCommands(window: Window) {
  const commands: unknown[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const body = request.postDataJSON();
    if (body?.call === "submit" || body?.call === "preview") commands.push(body);
  });
  return commands;
}

async function capture(window: Window, name: string) {
  const folder = process.env.TOO_LOUD_CAPO_CAPTURES;
  if (folder) await window.page.screenshot({ path: join(folder, name) });
}

type CapoControls = ReturnType<typeof capoControls>;

async function expectFretboard(capo: CapoControls, strings: number, highest: number, position: number | null) {
  const diagram = capo.dialog.locator(".capo-fretboard");
  expect(await diagram.getAttribute("aria-hidden")).toBe("true");
  expect(await capo.relative.innerText()).toBe(position === null ? "—" : String(highest - position));
  if (position === null) expect(await capo.preview.innerText()).toMatch(/^Capo preview unavailable/u);
  else if (position === 0) expect(await capo.preview.innerText()).toBe("No capo on this draft (fret 0).");
  else
    expect(await capo.preview.innerText()).toBe(
      `Draft capo at physical fret ${position} across all ${strings} strings.`,
    );

  const layout = await diagram.evaluate((element) => {
    const box = (node: Element) => {
      const { left, top, right, bottom } = node.getBoundingClientRect();
      return { left, top, right, bottom };
    };
    const scrollport = element.closest(".tuning-content");
    if (!scrollport) throw new Error("Missing the capo preview scrollport.");
    const clamp = element.querySelector(".capo-clamp");
    return {
      diagram: box(element),
      scrollport: box(scrollport),
      wires: Array.from(element.querySelectorAll(".capo-nut, .capo-fret"), box),
      strings: Array.from(element.querySelectorAll(".capo-string"), box),
      numbers: Array.from(element.querySelectorAll(".capo-string-number"), (label) => ({
        ...box(label),
        value: label.textContent,
      })),
      labels: Array.from(element.querySelectorAll("text:not(.capo-string-number)"), box),
      clamp: clamp && box(clamp),
      label: element.querySelector(".capo-selected-fret")?.textContent,
    };
  });
  const inside = (bounds: typeof layout.diagram, area: typeof layout.diagram) => {
    expect(bounds.left).toBeGreaterThanOrEqual(area.left);
    expect(bounds.right).toBeLessThanOrEqual(area.right);
    expect(bounds.top).toBeGreaterThanOrEqual(area.top);
    expect(bounds.bottom).toBeLessThanOrEqual(area.bottom);
  };
  inside(layout.diagram, layout.scrollport);
  expect(layout.wires).toHaveLength(highest + 1);
  expect(layout.strings).toHaveLength(strings);
  expect(layout.numbers.map(({ value }) => value)).toEqual(
    Array.from({ length: strings }, (_, index) => String(index + 1)),
  );
  const centerY = ({ top, bottom }: typeof layout.diagram) => (top + bottom) / 2;
  for (const [index, string] of layout.strings.entries()) {
    const number = layout.numbers[index];
    if (!number) throw new Error("Missing the physical string number.");
    const previous = layout.strings[index - 1];
    if (previous) expect(string.top).toBeGreaterThan(previous.bottom);
    expect(Math.abs(centerY(number) - centerY(string))).toBeLessThan(2);
    inside(string, layout.diagram);
  }
  for (const [index, label] of layout.labels.entries()) {
    inside(label, layout.diagram);
    const previous = layout.labels[index - 1];
    if (previous) expect(label.left).toBeGreaterThan(previous.right);
  }
  if (position === null || position === 0) {
    expect(layout.clamp).toBeNull();
    expect(layout.label).toBeUndefined();
    return;
  }
  const left = layout.wires[position - 1];
  const right = layout.wires[position];
  const first = layout.strings[0];
  const last = layout.strings.at(-1);
  if (!layout.clamp || !left || !right || !first || !last) throw new Error("Missing the projected clamp or fret.");
  expect(layout.label).toBe(String(position));
  expect(layout.clamp.left).toBeGreaterThan(left.right);
  expect(layout.clamp.right).toBeLessThan(right.left);
  expect(Math.abs((layout.clamp.left + layout.clamp.right - left.right - right.left) / 2)).toBeLessThan(1);
  expect(layout.clamp.top).toBeLessThan(first.top);
  expect(layout.clamp.bottom).toBeGreaterThan(last.bottom);
  inside(layout.clamp, layout.diagram);
}

async function expectStepsLocked(capo: CapoControls) {
  const draft = await capo.fret.inputValue();
  for (const step of [capo.lower, capo.raise]) {
    expect(await step.isDisabled()).toBe(true);
    await step.evaluate((element: HTMLButtonElement) => element.click());
  }
  expect(await capo.fret.inputValue()).toBe(draft);
}

test("the nine-string capo preview follows physical fret steps without applying the draft", async () => {
  const window = await desk.open();
  const capo = capoControls(window);
  const { page } = window;
  try {
    await window.choose("electricGuitar9");
    const heading = await capo.heading.innerText();
    const commands = watchCommands(window);
    await capo.opener.click();
    await capo.dialog.waitFor();
    expect(await capo.fret.inputValue()).toBe("0");
    expect(await capo.raise.count(), "the mounted capo dialog should have a one-fret step").toBe(1);
    expect(await capo.lower.isDisabled()).toBe(true);
    await expectFretboard(capo, 9, 24, 0);
    await capture(window, "preview-absent.png");
    await page.keyboard.press("Tab");
    expect(await focused(capo.raise)).toBe(true);
    await page.keyboard.press("Enter");
    expect(await capo.fret.inputValue()).toBe("1");
    expect(await focused(capo.raise)).toBe(true);
    await expectFretboard(capo, 9, 24, 1);
    await page.keyboard.press("Space");
    expect(await capo.fret.inputValue()).toBe("2");
    await expectFretboard(capo, 9, 24, 2);
    expect(await capo.heading.innerText()).toBe(heading);
    expect(commands).toEqual([]);
    await capo.lower.click();
    await page.keyboard.press("Enter");
    expect(await capo.fret.inputValue()).toBe("0");
    expect(await focused(capo.fret)).toBe(true);
    await expectFretboard(capo, 9, 24, 0);

    await capo.fret.fill("23");
    await page.keyboard.press("Tab");
    expect(await focused(capo.lower)).toBe(true);
    await page.keyboard.press("Tab");
    expect(await focused(capo.raise)).toBe(true);
    await page.keyboard.press("Space");
    expect(await capo.fret.inputValue()).toBe("24");
    expect(await capo.raise.isDisabled()).toBe(true);
    expect(await focused(capo.fret)).toBe(true);
    await expectFretboard(capo, 9, 24, 24);
    await capture(window, "preview-maximum.png");

    for (const invalid of ["25", "-1", "text", ""]) {
      await capo.fret.fill(invalid);
      expect(await capo.fret.inputValue()).toBe(invalid);
      expect(await capo.fret.getAttribute("aria-invalid")).toBe("true");
      await expectStepsLocked(capo);
      await expectFretboard(capo, 9, 24, null);
      expect(await capo.keep.isDisabled()).toBe(true);
      expect(await capo.adjust.isDisabled()).toBe(true);
      expect(await focused(capo.fret)).toBe(true);
    }
    await capture(window, "preview-invalid.png");
    await capo.fret.fill("0");
    await expectFretboard(capo, 9, 24, 0);
    expect(await capo.keep.isDisabled()).toBe(true);
    expect(await capo.adjust.isDisabled()).toBe(true);
    expect(await capo.heading.innerText()).toBe(heading);
    await capo.fret.fill("1");
    await capo.cancel.focus();
    expect(await focused(capo.cancel)).toBe(true);
    await capo.lower.evaluate((element: HTMLButtonElement) => element.click());
    expect(await capo.fret.inputValue()).toBe("0");
    expect(await focused(capo.cancel)).toBe(true);
    await capo.cancel.click();
    await window.settle();
    expect(await capo.heading.innerText()).toBe(heading);
    expect(await capo.fact("Capo")).toBe("None");
    expect(await button(page, "Undo").isDisabled()).toBe(true);
    expect(commands).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("the Track inspector applies a full capo to one linked note and preserves its nut tuning", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page } = window;
  const capo = capoControls(window);
  try {
    const before = (await window.change("0")).page;
    const commands = watchCommands(window);
    const original = firstNote(before);
    expect(await window.headOf("0")).toBeDefined();
    expect(await capo.fact("Capo")).toBe("None");
    await capo.opener.click();
    await page.getByRole("dialog").waitFor();
    expect(await capo.dialog.count(), "the shared dialog should open in Capo mode").toBe(1);
    expect(await focused(capo.fret)).toBe(true);
    expect(await capo.fret.inputValue()).toBe("0");
    expect(await capo.keep.isDisabled()).toBe(true);
    expect(await capo.adjust.isDisabled()).toBe(true);
    await capo.fret.fill("2");
    expect(await capo.dialog.innerText()).toContain("E2 A2 D3 G3 B3 E4");
    expect(await page.evaluate(() => [innerWidth, innerHeight, devicePixelRatio])).toEqual([1668, 1014, 2]);
    await expectFretboard(capo, 6, 22, 2);
    await capture(window, "wide.png");

    const { request, value } = await submit(window, capo.keep);
    expect(request.intent).toMatchObject({
      session: before.score.session,
      expected: before.score.revision,
      action: {
        do: "edit",
        edits: [{ do: "setCapo", part: before.score.parts[0]?.part, capo: 2, preserve: "frets", choices: [] }],
      },
    });
    expect(value.reply).toMatchObject({
      result: "done",
      operation: request.intent.operation,
      revision: (BigInt(before.score.revision) + 1n).toString(),
      change: { kind: "edited", notes: [], events: [] },
    });
    expect(value.page.score.session).toBe(before.score.session);
    expect(setup(value.page)).toEqual({ ...setup(before), capo: 2 });
    expect(firstNote(value.page)).toMatchObject({
      note: original.note,
      stop: { string: 1, fret: 0 },
      midi: 66,
      written: { step: "F", alteration: 1, octave: 5 },
      sounding: { step: "F", alteration: 1, octave: 4 },
    });
    expect(await capo.dialog.count()).toBe(0);
    expect(await window.hasFocus()).toBe(true);
    expect(await capo.fact("Capo")).toBe("2");
    expect(await capo.fact("Highest fret")).toBe("22");
    expect(await capo.fact("Sounding")).toBe("F♯4");
    expect(await capo.fact("Fingering")).toBe("String 1, fret 0");
    expect(await capo.heading.innerText()).toContain("Capo 2");
    const head = await window.headOf("0");
    expect(head).toBeDefined();
    await window.click(head);
    expect(await capo.fact("Notation")).toBe("Treble, octave down");
    expect(await capo.fact("Sounding")).toBe("F♯4");
    await window.click((await window.frets())[0]);
    expect(await capo.fact("Notation")).toBe("TAB");
    expect(await capo.fact("Sounding")).toBe("F♯4");
    expect(await window.boxes("selection")).toHaveLength(2);

    const { value: undone } = await submit(window, button(page, "Undo"));
    expect(undone.reply).toMatchObject({ result: "done", change: { kind: "undone" } });
    expect(setup(undone.page)).toEqual(setup(before));
    expect(firstNote(undone.page)).toEqual(original);
    expect(await capo.fact("Capo")).toBe("None");
    expect(await capo.fact("Sounding")).toBe("E4");
    const { value: redone } = await submit(window, button(page, "Redo"));
    expect(redone.reply).toMatchObject({ result: "done", change: { kind: "redone" } });
    expect(setup(redone.page)).toEqual(setup(value.page));
    expect(firstNote(redone.page)).toEqual(firstNote(value.page));

    await capo.opener.click();
    expect(await capo.fret.inputValue()).toBe("2");
    await expectFretboard(capo, 6, 22, 2);
    await capo.fret.fill("0");
    await expectFretboard(capo, 6, 22, 0);
    const { value: removed } = await submit(window, capo.keep);
    expect(removed.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(removed.page.score.session).toBe(before.score.session);
    expect(setup(removed.page)).toEqual(setup(before));
    expect(firstNote(removed.page)).toEqual(original);
    expect(await capo.fact("Capo")).toBe("None");
    expect(await capo.heading.innerText()).not.toContain("Capo 2");
    expect(commands).toHaveLength(4);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("preserving an open E requires an explicit string for the current capo value", async () => {
  const window = await desk.open();
  const capo = capoControls(window);
  const { page } = window;
  try {
    const before = (await window.change("0")).page;
    const original = firstNote(before);
    const commands = watchCommands(window);
    await capo.opener.click();

    const choices = async (target: number, stringTwoFret: number) => {
      const { request, value } = await submit(window, capo.adjust);
      expect(request.intent.action).toMatchObject({
        do: "edit",
        edits: [{ do: "setCapo", capo: target, preserve: "pitches", choices: [] }],
      });
      expect(value.page.score).toEqual(before.score);
      expect(value.reply).toMatchObject({
        result: "refused",
        refusal: {
          reason: "retuneChoices",
          retuneChoices: [{ note: original.note, stops: expect.arrayContaining([{ string: 2, fret: stringTwoFret }]) }],
        },
      });
    };

    // At 22, only relative fret zero exists. No string sounds E4 at the clamp.
    await capo.fret.fill("22");
    const impossible = await submit(window, capo.adjust);
    expect(impossible.value.reply).toMatchObject({ result: "refused" });
    expect(impossible.value.page.score).toEqual(before.score);
    expect(await capo.feedback.innerText()).toMatch(/play|string/iu);
    expect(await capo.adjust.isDisabled()).toBe(true);

    await capo.fret.fill("2");
    await choices(2, 3);
    expect(await capo.choice(1).getByRole("option").allTextContents()).toEqual([
      "Choose a string",
      "String 2, fret 3",
      "String 3, fret 7",
      "String 4, fret 12",
      "String 5, fret 17",
    ]);
    expect(await focused(capo.choice(1))).toBe(true);
    expect(await capo.adjust.isDisabled()).toBe(true);
    await capo.choice(1).selectOption("2");
    expect(await capo.adjust.isEnabled()).toBe(true);
    await capo.raise.click();
    expect(await capo.fret.inputValue()).toBe("3");
    expect(await focused(capo.raise)).toBe(true);
    await expectFretboard(capo, 6, 22, 3);
    expect(await capo.choice(1).count()).toBe(0);
    expect(await capo.feedback.innerText()).toBe("");
    await choices(3, 2);
    expect(await capo.choice(1).inputValue()).toBe("");
    await capo.choice(1).selectOption("2");
    await page.keyboard.press("Escape");
    expect(await capo.dialog.count()).toBe(0);
    expect(await focused(capo.opener)).toBe(true);
    expect(await capo.fact("Capo")).toBe("None");
    expect(commands).toHaveLength(3);

    await capo.opener.click();
    await capo.fret.fill("2");
    await choices(2, 3);
    expect(await capo.choice(1).inputValue()).toBe("");
    await capo.choice(1).selectOption("2");
    const adjusted = await submit(window, capo.adjust);
    expect(adjusted.request.intent).toMatchObject({
      expected: before.score.revision,
      action: {
        do: "edit",
        edits: [{ do: "setCapo", capo: 2, preserve: "pitches", choices: [{ note: original.note, string: 2 }] }],
      },
    });
    expect(adjusted.value.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(firstNote(adjusted.value.page)).toEqual({ ...original, stop: { string: 2, fret: 3 } });
    expect(setup(adjusted.value.page)).toEqual({ ...setup(before), capo: 2 });
    expect(await capo.fact("Sounding")).toBe("E4");
    expect(await capo.fact("Fingering")).toBe("String 2, fret 3");
    expect(await window.headOf("3")).toBeDefined();
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(commands).toHaveLength(5);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test.each([
  { direction: "raise", from: "2", to: "3" },
  { direction: "lower", from: "3", to: "2" },
] as const)("a capo $direction step transfers focus when it clears a choice", async ({ direction, from, to }) => {
  const window = await desk.open();
  const capo = capoControls(window);
  const { page } = window;
  try {
    const before = (await window.change("0")).page;
    const commands = watchCommands(window);
    await capo.opener.click();
    await capo.fret.fill(from);
    const { value } = await submit(window, capo.adjust);
    expect(value.reply).toMatchObject({ result: "refused", refusal: { reason: "retuneChoices" } });
    expect(value.page.score).toEqual(before.score);
    expect(commands).toHaveLength(1);

    const choice = capo.choice(1);
    await choice.selectOption("2");
    await choice.focus();
    expect(await focused(choice)).toBe(true);
    let extraCalls = 0;
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session") extraCalls++;
    });
    await capo[direction].evaluate((element: HTMLButtonElement) => element.click());
    await window.settle();
    expect(await capo.fret.inputValue()).toBe(to);
    expect(await choice.count()).toBe(0);
    expect(await page.evaluate(() => document.activeElement?.tagName)).toBe("INPUT");
    expect(await focused(capo.fret)).toBe(true);
    expect(extraCalls).toBe(0);

    await page.keyboard.press("Escape");
    expect(await capo.dialog.count()).toBe(0);
    expect(await focused(capo.opener)).toBe(true);
    expect(await capo.fact("Capo")).toBe("None");
    expect(extraCalls).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("the compact nine-string window keeps capo, retune and saved fingering separate", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const capo = capoControls(window);
  const { page } = window;
  try {
    await window.choose("electricGuitar9");
    await window.press(...Array(8).fill("ArrowDown"));
    const before = (await window.change("2", "3")).page;
    await window.press(window.shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    expect(await page.evaluate(() => [innerWidth, innerHeight, devicePixelRatio])).toEqual([720, 480, 1]);
    const commands = watchCommands(window);
    const original = firstNote(before);
    expect(original).toMatchObject({ midi: 48, stop: { string: 9, fret: 23 } });
    await window.togglePane("Inspector");
    await capo.opener.focus();
    await page.keyboard.press("Enter");
    await capo.dialog.waitFor();
    expect(await capo.dialog.innerText()).toContain("C♯1 F♯1 B1 E2 A2 D3 G3 B3 E4");
    await capo.fret.fill("2");

    const longFeedback = "Check the playable range for this track. ".repeat(90).trim();
    let hostRefusal: Submitted | undefined;
    await page.route("**/session", async (route) => {
      if (route.request().postDataJSON()?.call !== "submit") return route.continue();
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok: Submitted };
      if (ok.reply.result !== "refused") return route.fulfill({ response });
      hostRefusal = ok;
      return route.fulfill({
        response,
        json: { ok: { ...ok, reply: { ...ok.reply, refusal: { ...ok.reply.refusal, message: longFeedback } } } },
      });
    });
    const impossible = await submit(window, capo.keep);
    await page.unroute("**/session");
    expect(hostRefusal?.reply).toMatchObject({ result: "refused", refusal: { reason: "unplayableRetune" } });
    expect(hostRefusal?.page.score).toEqual(before.score);
    expect(impossible.value.page.score).toEqual(before.score);
    expect(await capo.fact("Capo")).toBe("None");
    expect(await capo.feedback.innerText()).toContain(longFeedback);
    expect(await capo.keep.isDisabled()).toBe(true);
    expect(await capo.adjust.isEnabled()).toBe(true);
    expect(await capo.feedback.evaluate((node) => node.scrollHeight > node.clientHeight)).toBe(true);
    await expectFretboard(capo, 9, 24, 2);
    expect(
      await capo.dialog.evaluate((dialog) => {
        const content = dialog.querySelector(".tuning-content");
        return (
          dialog.scrollWidth === dialog.clientWidth &&
          content?.scrollWidth === content?.clientWidth &&
          document.documentElement.scrollWidth === globalThis.innerWidth &&
          document.documentElement.scrollHeight === globalThis.innerHeight
        );
      }),
    ).toBe(true);
    for (const control of [capo.fret, capo.lower, capo.raise, capo.keep, capo.cancel, capo.adjust, capo.feedback]) {
      const bounds = await control.boundingBox();
      if (!bounds) throw new Error("Missing a compact capo action.");
      expect(bounds.x).toBeGreaterThanOrEqual(0);
      expect(bounds.x + bounds.width).toBeLessThanOrEqual(720);
      expect(bounds.y).toBeGreaterThanOrEqual(0);
      expect(bounds.y + bounds.height).toBeLessThanOrEqual(480);
    }
    await capture(window, "compact-error.png");
    const policy = capo.dialog.getByText("Adjust the Fingering preserves pitches and may require a new string.", {
      exact: true,
    });
    const policyBox = await policy.boundingBox();
    const contentBox = await capo.dialog.locator(".tuning-content").boundingBox();
    if (!policyBox || !contentBox) throw new Error("Missing the compact capo policy.");
    expect(policyBox.y + policyBox.height).toBeLessThanOrEqual(contentBox.y + contentBox.height);
    expect(await focused(capo.feedback)).toBe(true);
    await page.keyboard.press("End");
    await expect.poll(() => capo.feedback.evaluate((node) => node.scrollTop)).toBeGreaterThan(0);

    await capo.lower.click();
    expect(await capo.fret.inputValue()).toBe("1");
    expect(await capo.feedback.innerText()).toBe("");
    expect(await capo.dialog.innerText()).toContain("Highest relative fret 23");
    await capture(window, "compact.png");
    const { value: clamped } = await submit(window, capo.keep);
    expect(clamped.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(setup(clamped.page)).toEqual({ ...setup(before), capo: 1 });
    expect(firstNote(clamped.page)).toMatchObject({ note: original.note, midi: 49, stop: original.stop });

    const tuning = page.getByRole("dialog", { name: "Tuning", exact: true });
    await button(capo.track, "Edit tuning").click();
    expect(await button(tuning, "Keep the Fingering").isDisabled()).toBe(true);
    expect(await tuning.getByRole("textbox").count()).toBe(9);
    await tuning.getByRole("textbox", { name: "String 9 pitch", exact: true }).fill("D1");
    const retuned = await submit(window, button(tuning, "Keep the Fingering"));
    expect(retuned.request.intent.action).toMatchObject({
      do: "edit",
      edits: [{ do: "retuneElectric", preserve: "frets", choices: [] }],
    });
    expect(retuned.value.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(setup(retuned.value.page)).toMatchObject({ capo: 1, highestFret: 24 });
    expect(setup(retuned.value.page).strings[8]?.midi).toBe(26);
    expect(firstNote(retuned.value.page)).toMatchObject({ note: original.note, midi: 50, stop: original.stop });
    expect(await focused(button(capo.track, "Edit tuning"))).toBe(true);
    expect(commands).toHaveLength(3);

    await window.togglePane("Inspector");
    const { value: saved } = await call<ProjectResult>(
      window,
      "project",
      () => button(page, "Save project").click(),
      "save",
    );
    if (saved.kind !== "saved") throw new Error("Missing the saved capoed project.");
    const id = saved.project.id;
    await button(page, `Project library, Project ${id} · Saved`).click();
    await call<ProjectResult>(window, "project", () => button(page, "Close project…").click(), "closeProject");

    const freshDesk = await Desk.start();
    try {
      const fresh = await freshDesk.open();
      await button(fresh.page, /^Project library, Unsaved score/).click();
      const { value: opened } = await call<ProjectResult>(
        fresh,
        "project",
        () => button(fresh.page, `Open Project ${id}`).click(),
        "open",
      );
      if (opened.kind !== "opened") throw new Error("Missing the reopened capoed project.");
      expect(opened.page.score.session).not.toBe(before.score.session);
      expect(opened.page).toMatchObject({ canUndo: false, project: { id, dirty: false } });
      expect(setup(opened.page)).toEqual(setup(retuned.value.page));
      const reopened = firstNote(opened.page);
      expect(reopened).toMatchObject({ midi: 50, stop: original.stop });
      expect(await fresh.headOf("23")).toBeDefined();
      await fresh.click((await fresh.frets())[0]);
      const reopenedCapo = capoControls(fresh);
      expect(await reopenedCapo.fact("Capo")).toBe("1");
      expect(await reopenedCapo.fact("Sounding")).toBe("D3");
      expect(await reopenedCapo.fact("Fingering")).toBe("String 9, fret 23");
      const reopenedCommands = watchCommands(fresh);
      await reopenedCapo.opener.click();
      expect(await reopenedCapo.fret.inputValue()).toBe("1");
      await expectFretboard(reopenedCapo, 9, 24, 1);
      await reopenedCapo.cancel.click();
      expect(reopenedCommands).toEqual([]);
      expect(fresh.complaints).toEqual([]);
    } finally {
      await freshDesk.end();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a stale capo reply cannot restore the old opener when the draft closes", async () => {
  const window = await desk.open();
  const capo = capoControls(window);
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await button(capo.track, "Select track 2").click();
    await window.settle();
    const commands = watchCommands(window);
    await capo.opener.click();
    await capo.dialog.waitFor();
    await window.press("Escape");
    expect(await focused(capo.opener)).toBe(true);

    const bar = page.getByLabel("Bar", { exact: true });
    await bar.focus();
    await capo.opener.evaluate((element: HTMLButtonElement) => element.click());
    await capo.dialog.waitFor();
    expect(await focused(capo.fret)).toBe(true);
    await window.press("Escape");
    expect(await focused(bar)).toBe(true);
    expect(commands).toEqual([]);

    let injected = false;
    let concurrent: Submitted | undefined;
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      const intent: Intent | undefined = request?.call === "submit" ? request.intent : undefined;
      const edit = intent?.action.do === "edit" ? intent.action.edits[0] : undefined;
      if (injected || !intent || edit?.do !== "setCapo") return route.continue();
      injected = true;
      const response = await route.fetch({
        postData: {
          ...request,
          intent: {
            ...intent,
            operation: randomUUID().replaceAll("-", ""),
            action: { do: "edit", edits: [{ ...edit, capo: 4 }] },
          },
        },
      });
      const { ok } = (await response.json()) as { ok?: Submitted };
      concurrent = ok;
      return route.fulfill({ response: await route.fetch() });
    });
    await capo.opener.click();
    await capo.fret.fill("2");
    const stale = await submit(window, capo.keep);
    expect(concurrent?.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(stale.value.reply).toEqual({ result: "stale", current: concurrent?.page.score.revision });
    expect(stale.value.page.score).toEqual(concurrent?.page.score);
    expect(stale.value.page.score.parts[1]?.instrument).toMatchObject({ capo: 4 });
    expect(await capo.feedback.innerText()).toMatch(/changed|current/u);
    await expectStepsLocked(capo);
    await expectFretboard(capo, 6, 22, null);
    await capo.cancel.click();
    expect(await capo.dialog.count()).toBe(0);
    expect(await capo.fact("Capo")).toBe("4");
    expect(await button(capo.track, "Select track 2").getAttribute("aria-pressed")).toBe("true");
    expect(await focused(capo.opener), "the retired source must relinquish opener focus").toBe(false);
    await window.press("Enter");
    expect(await capo.dialog.count()).toBe(0);
    expect(await capo.fact("Capo")).toBe("4");
    expect(commands).toHaveLength(1);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("the deferred capo handoff yields to another focus change or setup opener", async () => {
  const window = await desk.open();
  const capo = capoControls(window);
  const { page } = window;
  try {
    await window.choose("electricGuitar6");
    const commands = watchCommands(window);
    await capo.opener.click();
    await capo.dialog.evaluate((dialog: HTMLDialogElement) => {
      const close = dialog.close.bind(dialog);
      const bar = document.querySelector<HTMLInputElement>('.position input[name="bar"]');
      if (!bar) throw new Error("Missing the Bar field.");
      dialog.close = (returnValue) => {
        close(returnValue);
        queueMicrotask(() => {
          bar.focus();
          bar.blur();
        });
      };
    });
    await window.press("Escape");
    expect(await capo.dialog.count()).toBe(0);
    expect(await page.evaluate(() => document.activeElement === document.body)).toBe(true);

    await capo.opener.click();
    await capo.dialog.evaluate((dialog: HTMLDialogElement) => {
      const close = dialog.close.bind(dialog);
      const tuning = document.querySelector<HTMLButtonElement>(".inspector .edit-tuning");
      if (!tuning) throw new Error("Missing the Edit tuning control.");
      dialog.close = (returnValue) => {
        close(returnValue);
        queueMicrotask(() => tuning.click());
      };
    });
    await window.press("Escape");
    const tuning = page.getByRole("dialog", { name: "Tuning", exact: true });
    await tuning.waitFor();
    expect(await focused(tuning.getByRole("textbox", { name: "String 1 pitch", exact: true }))).toBe(true);
    await button(tuning, "Cancel").click();
    expect(await focused(button(capo.track, "Edit tuning"))).toBe(true);
    expect(commands).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a delayed and lost capo reply checks the committed operation once and leaves newer focus alone", async () => {
  const window = await desk.open();
  const capo = capoControls(window);
  const { page } = window;
  const firstCommit = deferred<Submitted>();
  const deliverLost = deferred<void>();
  const replayArrived = deferred<Submitted>();
  const deliverReplay = deferred<void>();
  try {
    await window.choose("electricGuitar6");
    const before = (await window.change("0")).page;
    const selectedTab = page.locator(".document-tab[aria-selected=true]");
    const tab = await selectedTab.getAttribute("data-document");
    expect(await page.locator(".document-tab").count()).toBe(2);
    const attempts: Intent[] = [];
    let loseReply = true;
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request?.call === "read" && request.session === before.score.session && loseReply && attempts.length) {
        return route.fulfill({ json: { ok: null } });
      }
      if (request?.call !== "submit") return route.continue();
      attempts.push(request.intent);
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok: Submitted };
      if (loseReply) {
        if (attempts.length === 1) {
          firstCommit.resolve(ok);
          await deliverLost.promise;
        }
        return route.fulfill({ response, json: { ok: null } });
      }
      replayArrived.resolve(ok);
      await deliverReplay.promise;
      return route.fulfill({ response });
    });

    await capo.opener.click();
    await capo.fret.fill("2");
    await capo.keep.click();
    const committed = await firstCommit.promise;
    expect(committed.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(await capo.dialog.getByText("Checking capo…", { exact: true }).count()).toBe(1);
    expect(await capo.fret.isDisabled()).toBe(true);
    await expectStepsLocked(capo);
    await expectFretboard(capo, 6, 24, 2);
    expect(await capo.cancel.isDisabled()).toBe(true);
    await page.keyboard.press("Escape");
    await page.keyboard.press("Control+Tab");
    await page.keyboard.press(window.shortcuts.undo.replace(/z$/u, "s"));
    expect(await selectedTab.getAttribute("data-document")).toBe(tab);
    expect(await capo.dialog.count()).toBe(1);
    expect(attempts).toHaveLength(1);

    deliverLost.resolve();
    await capo.retry.waitFor();
    expect(await capo.fret.inputValue()).toBe("2");
    expect(await capo.fret.isDisabled()).toBe(true);
    await expectStepsLocked(capo);
    await expectFretboard(capo, 6, 24, 2);
    expect(await capo.cancel.isDisabled()).toBe(true);
    expect(await capo.feedback.innerText()).toMatch(/result|confirm|answer/iu);
    expect(await capo.keep.count()).toBe(0);
    expect(await capo.fact("Capo")).toBe("None");
    await page.keyboard.press("Escape");
    expect(await capo.dialog.count()).toBe(1);

    loseReply = false;
    await capo.retry.click();
    const replay = await replayArrived.promise;
    expect(replay.reply).toEqual(committed.reply);
    expect(replay.page.score.revision).toBe((BigInt(before.score.revision) + 1n).toString());
    expect(firstNote(replay.page)).toMatchObject({ midi: 66, stop: { string: 1, fret: 0 } });
    expect(attempts).toHaveLength(3);
    expect(attempts.every((intent) => JSON.stringify(intent) === JSON.stringify(attempts[0]))).toBe(true);

    // Give focus to a later modal while the confirmed reply is still held.
    await page.evaluate(() => {
      const later = document.createElement("dialog");
      later.id = "later-focus";
      const control = document.createElement("button");
      control.textContent = "Later control";
      later.append(control);
      document.body.append(later);
      later.showModal();
      control.focus();
    });
    const later = button(page.locator("#later-focus"), "Later control");
    expect(await focused(later)).toBe(true);
    deliverReplay.resolve();
    await page.locator(".capo-dialog").waitFor({ state: "detached" });
    expect(await focused(later)).toBe(true);
    await page.locator("#later-focus").evaluate((element: HTMLDialogElement) => {
      element.close();
      element.remove();
    });
    expect(await capo.fact("Capo")).toBe("2");
    expect(await capo.fact("Sounding")).toBe("F♯4");
    expect(await selectedTab.getAttribute("data-document")).toBe(tab);
    await capo.opener.click();
    expect(await capo.fret.inputValue()).toBe("2");
    expect(await capo.retry.count()).toBe(0);
    await capo.cancel.click();
    expect(window.complaints).toEqual([]);
  } finally {
    deliverLost.resolve();
    deliverReplay.resolve();
    await page.close();
  }
});

test("the inherited Electric 6/22 keeps its physical neck and existing tuning prompt (synthetic open)", async () => {
  const window = await desk.open();
  const capo = capoControls(window);
  const { page } = window;
  const tuning = page.getByRole("dialog", { name: "Tuning", exact: true });
  const keep = button(tuning, "Keep the Fingering");
  try {
    const commands = watchCommands(window);
    let clamp = 0;
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request?.call !== "open" || request.score !== "electricGuitar6") return route.continue();
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok: Page };
      // Exercise the legacy presentation with a synthetic setup on a real open reply. The Rust
      // session's legacy tests qualify persistence and both accepted transitions separately.
      const parts = ok.score.parts.map((part) =>
        part.instrument.kind === "fretted"
          ? { ...part, instrument: { ...part.instrument, highestFret: 22, capo: clamp } }
          : part,
      );
      return route.fulfill({ response, json: { ok: { ...ok, score: { ...ok.score, parts } } } });
    });
    await window.choose("electricGuitar6");
    expect(await capo.fact("Highest fret")).toBe("22");
    await capo.opener.click();
    await expectFretboard(capo, 6, 22, 0);
    await capo.cancel.click();
    await button(capo.track, "Edit tuning").click();
    expect(await tuning.innerText()).toContain("extends this neck from 22 to 24 frets");
    expect(await keep.isEnabled()).toBe(true);
    await button(tuning, "Cancel").click();

    clamp = 2;
    await window.choose("electricGuitar6");
    expect(await capo.fact("Capo")).toBe("2");
    expect(await capo.fact("Highest fret")).toBe("22");
    await capo.opener.click();
    await expectFretboard(capo, 6, 22, 2);
    await capo.fret.fill("22");
    await expectFretboard(capo, 6, 22, 22);
    await capo.cancel.click();
    await button(capo.track, "Edit tuning").click();
    expect(await tuning.locator(".tuning-neck").innerText()).toBe("22 frets");
    expect(await keep.isDisabled()).toBe(true);
    expect(await button(tuning, "Adjust the Fingering").isDisabled()).toBe(true);
    await tuning.getByRole("textbox", { name: "String 6 pitch", exact: true }).fill("D2");
    expect(await tuning.innerText()).toContain("extends this neck from 22 to 24 frets");
    expect(await keep.isEnabled()).toBe(true);
    await button(tuning, "Cancel").click();
    expect(await capo.fact("Capo")).toBe("2");
    expect(commands).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("capo accepts integer text only and keeps pending digits and unrelated controls intact", async () => {
  const window = await desk.open();
  const capo = capoControls(window);
  const { page } = window;
  try {
    const commands = watchCommands(window);
    expect(await button(capo.track, "Edit tuning").count()).toBe(0);
    expect(await button(capo.heading, "Edit capo").count()).toBe(0);
    const score = page.getByRole("application", { name: "Score", exact: true });
    await score.focus();
    await window.press("2");
    expect(await capo.opener.isDisabled()).toBe(true);
    await capo.opener.evaluate((element: HTMLButtonElement) => element.click());
    expect(await page.getByRole("dialog").count()).toBe(0);
    await window.press("Escape");
    expect(await capo.opener.isEnabled()).toBe(true);
    expect(await window.text()).toContain("empty");

    await capo.opener.focus();
    await page.keyboard.press("Enter");
    expect(await capo.dialog.getByRole("button", { name: /Play|Sharps|Flats|Detail/u }).count()).toBe(0);
    expect(await capo.dialog.getByRole("combobox").count()).toBe(0);
    expect(await capo.dialog.getByRole("textbox").count()).toBe(1);
    expect(await capo.dialog.innerText()).toMatch(/Current capo 0.*Enter 0 to remove/su);
    expect(await capo.dialog.innerText()).toContain("Physical neck limit 22");
    await expectFretboard(capo, 6, 22, 0);
    await capo.raise.click();
    await expectFretboard(capo, 6, 22, 1);
    await capo.raise.click();
    await expectFretboard(capo, 6, 22, 2);
    for (const invalid of ["", "-1", "1.5", "2e1", "23", "text", "99999999999999999999999"]) {
      await capo.fret.fill(invalid);
      expect(await capo.fret.inputValue()).toBe(invalid);
      expect(await capo.fret.getAttribute("aria-invalid")).toBe("true");
      expect(await capo.keep.isDisabled(), invalid).toBe(true);
      expect(await capo.adjust.isDisabled(), invalid).toBe(true);
      expect(await capo.feedback.innerText()).toContain("0 through 22");
      await expectStepsLocked(capo);
      await expectFretboard(capo, 6, 22, null);
    }
    await capo.fret.fill("21");
    await capo.raise.click();
    expect(await capo.fret.inputValue()).toBe("22");
    expect(await capo.raise.isDisabled()).toBe(true);
    expect(await focused(capo.fret)).toBe(true);
    await expectFretboard(capo, 6, 22, 22);
    await capo.fret.fill("0");
    await expectFretboard(capo, 6, 22, 0);
    expect(await capo.keep.isDisabled()).toBe(true);
    expect(await capo.adjust.isDisabled()).toBe(true);
    await capo.fret.fill("12");
    expect(await capo.keep.isEnabled()).toBe(true);
    await capo.keep.focus();
    await capo.keep.evaluate((control) => {
      const repeat = new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true });
      if (control.dispatchEvent(repeat)) throw new Error("Repeated Enter was not consumed.");
      control.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
      if (control instanceof HTMLButtonElement) control.click();
      control.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
    });
    await capo.cancel.click();
    expect(await focused(capo.opener)).toBe(true);
    expect(await button(page, "Undo").isDisabled()).toBe(true);
    expect(commands).toEqual([]);

    await window.choose("piano");
    expect(await capo.opener.count()).toBe(0);
    expect(await button(capo.track, "Edit tuning").count()).toBe(0);
    await window.choose("electricGuitar9");
    expect(await capo.opener.count()).toBe(1);
    expect(await button(capo.track, "Edit tuning").count()).toBe(1);
    expect(await button(capo.heading, "Edit tuning from score").count()).toBe(1);
    expect(await button(capo.heading, "Edit capo").count()).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
