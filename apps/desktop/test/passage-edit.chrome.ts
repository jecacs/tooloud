import { randomUUID } from "node:crypto";
import type { Cell } from "@too-loud/notation-adapter";
import type { Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Intent, Page, Reply, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(async () => {
  await desk?.end();
});

const command = (window: Window, key: string) => `${window.shortcuts.undo.split("+")[0]}+${key}`;
const button = (window: Window, name: string) => window.page.getByRole("button", { name, exact: true });
const scope = (window: Window) => window.page.getByRole("status", { name: "Beat selection scope", exact: true });

type Event = Exclude<Cell, { kind: "space" }>;

function events(page: Page, track: number, number: number) {
  const { staff, bar } = location(page, track, number);
  const projected = staff.bars.find(({ measure }) => measure === bar.measure);
  if (!projected) throw new Error(`Missing projected bar ${number} on track ${track}.`);
  return projected.voices.find(({ voice }) => voice === 1)?.cells.filter((cell) => cell.kind !== "space") ?? [];
}

function location(page: Page, track: number, number: number) {
  const part = page.score.parts[track - 1];
  const staff = part?.staves[0];
  const bar = page.score.measures.find((measure) => measure.number === number);
  if (!part || !staff || !bar) throw new Error(`Missing track ${track} or bar ${number}.`);
  return { part, staff, bar: { measure: bar.measure, number } };
}

function range(page: Page, track: number, number: number, first: string, last = first) {
  const { part, staff, bar } = location(page, track, number);
  const endpoint = (onset: string) => {
    const event = events(page, track, number).find((cell) => cell.onset === onset);
    if (!event) throw new Error(`Missing written event at ${number} + ${onset}.`);
    return { bar, onset, event: event.event };
  };
  return { part: part.part, staff: staff.staff, voice: 1, from: endpoint(first), to: endpoint(last) };
}

function at(page: Page, track: number, number: number, onset: string) {
  const { part, staff, bar } = location(page, track, number);
  return { part: part.part, staff: staff.staff, voice: 1, bar, onset };
}

// This fixture describes the submitted wire shape independently of the editor implementation.
type Passage =
  | { command: "copy" | "cut"; range: ReturnType<typeof range>; previous: string | null }
  | { command: "clear"; range: ReturnType<typeof range> }
  | {
      command: "paste";
      at: ReturnType<typeof at>;
      range?: ReturnType<typeof range>;
      clipboard: string;
      replace: boolean;
    }
  | {
      command: "technique";
      range: ReturnType<typeof range>;
      technique: "setLetRing" | "setPalmMute" | "dead" | "staccato" | "accent" | "heavyAccent" | "tenuto";
      enabled: boolean;
    };

async function submit(window: Window, before: Page, passage: Passage, run: () => Promise<unknown>) {
  const answers: Response[] = [];
  const capture = (response: Response) => {
    if (new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "submit") {
      answers.push(response);
    }
  };
  window.page.on("response", capture);
  try {
    await run();
    await window.settle();
    expect(answers, `one ${passage.command} submit`).toHaveLength(1);
    const [response] = answers;
    if (!response) throw new Error("Missing submit response.");
    const { intent, page } = response.request().postDataJSON() as {
      intent: Omit<Intent, "action"> & { action: object };
      page: { staff: string; voice: number };
    };
    expect(intent).toEqual({
      session: before.score.session,
      expected: before.score.revision,
      operation: expect.stringMatching(/^[0-9a-f]{32}$/u),
      action: { do: "beats", passage },
    });
    const target = passage.command === "paste" ? passage.at : passage.range;
    expect(page).toMatchObject({ staff: target.staff, voice: target.voice });
    const result = (await response.json()) as {
      ok?: Submitted & { beatClipboard?: { token: string; count: number } | null };
      error?: unknown;
    };
    if (!result.ok) throw new Error(`Missing passage reply: ${JSON.stringify(result.error)}`);
    return { ...result.ok, intent };
  } finally {
    window.page.off("response", capture);
  }
}

function sameHistory(before: Page, after: Page) {
  expect(after.score).toEqual(before.score);
  expect(after.lastOperation).toBe(before.lastOperation);
  expect(after.canUndo).toBe(before.canUndo);
  expect(after.canRedo).toBe(before.canRedo);
  expect(after.scratchDirty).toBe(before.scratchDirty);
}

function oneRevision(before: Page, result: Submitted, kind: "edited" | "undone" | "redone" = "edited") {
  const revision = String(BigInt(before.score.revision) + 1n);
  expect(result.reply).toMatchObject({ result: "done", revision, change: { kind } });
  expect(result.page.score.revision).toBe(revision);
}

function refused(reply: Reply) {
  expect(reply).toMatchObject({ result: "refused" });
}

function values(cells: readonly Event[]) {
  return cells.map((cell) => ({
    kind: cell.kind,
    value: cell.value,
    onset: cell.onset,
    notes:
      cell.kind === "notes"
        ? cell.notes.map(({ stop, written, sounding, midi, articulation, letRing, palmMute }) => ({
            stop,
            written,
            sounding,
            midi,
            articulation,
            letRing,
            palmMute,
          }))
        : undefined,
  }));
}

function withDescendingCandidateOnFirstString(left: Event | undefined, right: Event | undefined) {
  if (left?.kind !== "notes" || right?.kind !== "notes") throw new Error("Missing attacks on either side of the paste");
  const from = left.notes.find(({ stop }) => stop?.string === 1);
  const to = right.notes.find(({ stop }) => stop?.string === 1);
  if (!from?.stop || !to?.stop) throw new Error("Missing fretted tones on the first string");
  expect(from.stop.fret).toBeGreaterThan(to.stop.fret);
  return {
    ...left,
    notes: left.notes.map((note) =>
      note === from ? { ...note, transitionCandidate: { note: to.note, ascending: false } } : note,
    ),
  };
}

function signal() {
  let resolve!: () => void;
  const promise = new Promise<void>((ready) => {
    resolve = ready;
  });
  return { promise, resolve };
}

function losePassageReply(window: Window, lose: (intent: Intent) => boolean, hold?: Promise<void>) {
  const requests: { intent: Intent; page: object }[] = [];
  const answers: Submitted[] = [];
  const { promise: withheld, resolve } = signal();
  const install = window.page.route("**/session", async (route) => {
    const request = route.request().postDataJSON();
    if (request?.call !== "submit" || request.intent.action.do !== "beats") return route.continue();
    requests.push(request);
    const response = await route.fetch();
    const { ok } = (await response.json()) as { ok: Submitted };
    answers.push(ok);
    if (lose(request.intent)) {
      resolve();
      await hold;
      await route.fulfill({ json: { ok: null } });
    } else {
      await route.fulfill({ response });
    }
  });
  return { install, requests, answers, withheld };
}

async function clickFret(window: Window, fret: string) {
  await window.click((await window.frets()).find(({ text }) => text === fret));
}

async function selectTrack(window: Window, track: number) {
  await window.page
    .locator(".inspector")
    .getByRole("button", { name: `Select track ${track}`, exact: true })
    .click();
  await window.settle();
}

test.each([
  { method: "Copy", selected: true },
  { method: "Copy", selected: false },
  { method: "Cut", selected: true },
])("Enter checks a lost Edit $method reply without a refocus (range=$selected)", async ({ method, selected }) => {
  const window = await desk.open();
  const { page } = window;
  try {
    await window.press("3", "ArrowRight");
    const before = (await window.change("5")).page;
    await window.press("ArrowLeft");
    if (selected) await window.press("Shift+ArrowRight");
    let first = true;
    const delivery = losePassageReply(window, () => {
      const lose = first;
      first = false;
      return lose;
    });
    await delivery.install;
    await button(window, "Edit").click();
    await page.getByRole("menuitem", { name: method, exact: true }).click();
    await delivery.withheld;
    await expect.poll(() => page.locator(".bar-notice").innerText()).toContain("Press Enter");
    expect(await window.hasFocus()).toBe(true);
    expect(delivery.requests).toHaveLength(1);
    await window.press(method === "Cut" ? command(window, "n") : command(window, "w"));
    expect(await page.getByRole("tablist", { name: "Open scores" }).getByRole("tab").count()).toBe(1);
    expect(await page.locator(".document-feedback").count()).toBe(0);
    await window.press("Enter");
    const [sent, retried] = delivery.requests;
    expect(delivery.requests).toHaveLength(2);
    expect(retried).toEqual(sent);
    const [original, checked] = delivery.answers;
    if (!original || !checked) throw new Error("Missing original and recovered receipts.");
    expect(checked.reply).toEqual(original.reply);
    expect(checked.beatClipboard).toEqual(original.beatClipboard);
    expect(checked.beatClipboard?.count).toBe(selected ? 2 : 1);
    expect(await page.locator(".document-feedback").count()).toBe(0);
    if (method === "Copy") {
      sameHistory(before, checked.page);
      expect((await window.frets()).map(({ text }) => text)).toEqual(["3", "5"]);
    } else {
      oneRevision(before, checked);
      expect((await window.frets()).map(({ text }) => text)).toEqual([]);
      const undone = await window.change(window.shortcuts.undo);
      expect(undone.page.score.parts).toEqual(before.score.parts);
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test.each(["question", "confirmed", "focus moved"] as const)("recovers a lost Paste reply (%s)", async (mode) => {
  const window = await desk.open();
  const { page } = window;
  const hold = signal();
  try {
    await window.press("3", "ArrowRight");
    const before = (await window.change("5")).page;
    await window.press("ArrowLeft");
    const copied = await window.change(command(window, "c"));
    await window.press("ArrowRight", "Shift+ArrowLeft", "Shift+ArrowRight");
    let lost = false;
    const delivery = losePassageReply(
      window,
      (intent) => {
        if (intent.action.do !== "beats" || intent.action.passage.command !== "paste" || lost) return false;
        if (intent.action.passage.replace !== (mode === "confirmed")) return false;
        lost = true;
        return true;
      },
      mode === "focus moved" ? hold.promise : undefined,
    );
    await delivery.install;
    await button(window, "Edit").click();
    await page.getByRole("menuitem", { name: "Paste", exact: true }).click();
    const modal = page.getByRole("dialog", { name: "Replace selected beats?", exact: true });
    const accept = modal.getByRole("button", { name: "Replace contents", exact: true });
    if (mode === "confirmed") await accept.click();
    await delivery.withheld;
    if (mode === "focus moved") {
      await page.getByLabel("Bar", { exact: true }).focus();
      hold.resolve();
    }
    await expect.poll(() => page.locator(".bar-notice").innerText()).toContain("Press Enter");
    if (mode === "focus moved") {
      expect(await page.getByLabel("Bar", { exact: true }).evaluate((field) => field === document.activeElement)).toBe(
        true,
      );
      await page.getByRole("application", { name: "Score" }).focus();
    } else {
      expect(await window.hasFocus()).toBe(true);
    }
    const sent = delivery.requests.length;
    await window.press("Enter");
    expect(delivery.requests).toHaveLength(sent + 1);
    expect(delivery.requests[sent]).toEqual(delivery.requests[sent - 1]);
    expect(delivery.answers[sent]?.reply).toEqual(delivery.answers[sent - 1]?.reply);
    if (mode !== "confirmed") {
      expect(await modal.isVisible()).toBe(true);
      expect((await window.frets()).map(({ text }) => text)).toEqual(["3", "5"]);
      if (mode === "focus moved") {
        await window.press("Escape");
        expect(await modal.count()).toBe(0);
        return;
      }
      await accept.click();
      await window.settle();
    }
    const [proposal, , applied] = delivery.requests;
    expect(delivery.requests).toHaveLength(3);
    expect(proposal?.intent.action).toMatchObject({ passage: { replace: false } });
    expect(applied?.intent.action).toMatchObject({
      passage: { replace: true, clipboard: copied.beatClipboard?.token },
    });
    expect(applied?.intent.operation).not.toBe(proposal?.intent.operation);
    const answer = delivery.answers.at(-1);
    if (!answer) throw new Error("Missing replacement receipt.");
    oneRevision(before, answer);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["3", "3"]);
    await page.getByRole("application", { name: "Score" }).focus();
    const undone = await window.change(window.shortcuts.undo);
    expect(undone.page.score.parts).toEqual(before.score.parts);
    expect(window.complaints).toEqual([]);
  } finally {
    hold.resolve();
    await page.close();
  }
});

test("copies the selected chord and two attacks from one of two guitars, then fills an exact gap", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  try {
    await window.choose("guitarDuo");
    await window.press("ArrowRight", "ArrowRight", "ArrowRight", "7");
    await window.goTo(2);
    await window.press("8");
    await selectTrack(window, 2);
    await window.goTo(3);
    await window.press("9");
    await window.goTo(2);
    await window.press("6");
    await window.goTo(1);
    await window.press("ArrowRight", "ArrowDown", "3", "Enter", "ArrowRight", "4", "ArrowRight");
    const before = (await window.change("5")).page;
    await clickFret(window, "3");
    await window.press("Shift+ArrowRight", "Shift+ArrowRight");
    const anchor = await window.text();
    expect(anchor).toMatch(/^Bar 1, beat 2, string 2:/);
    expect(await scope(window).innerText()).toContain("Selected beats 1.2–1.4 · Guitar 2 · Voice 1");

    const copied = await submit(
      window,
      before,
      {
        command: "copy",
        range: range(before, 2, 1, "1", "3"),
        previous: null,
      },
      () => window.press(command(window, "c")),
    );
    const token = `${copied.intent.session}:${copied.intent.operation}`;
    expect(copied.beatClipboard).toEqual({ token, count: 3 });
    expect(copied.reply).toMatchObject({ result: "done", change: { kind: "unchanged" } });
    sameHistory(before, copied.page);
    expect(await window.text()).toBe(anchor);
    expect(await scope(window).innerText()).toContain("Selected beats 1.2–1.4");

    await window.press("Escape");
    await window.goTo(2);
    await window.press("ArrowRight");
    expect(await window.text()).toMatch(/^Bar 2, beat 2,.*empty/i);
    const pasted = await submit(
      window,
      before,
      {
        command: "paste",
        at: at(before, 2, 2, "1"),
        clipboard: token,
        replace: false,
      },
      () => window.press(command(window, "v")),
    );
    oneRevision(before, pasted);
    expect(await window.page.getByRole("dialog", { name: "Replace selected beats?", exact: true }).count()).toBe(0);
    expect(await window.text()).toMatch(/^Bar 2, beat 2,/);
    expect(await scope(window).count()).toBe(0);

    const source = events(before, 2, 1).slice(1);
    expect(source.map((cell) => (cell.kind === "notes" ? cell.notes.map(({ stop }) => stop) : []))).toEqual([
      [
        { string: 1, fret: 0 },
        { string: 2, fret: 3 },
      ],
      [{ string: 2, fret: 4 }],
      [{ string: 2, fret: 5 }],
    ]);
    const target = events(pasted.page, 2, 2).slice(1);
    expect(values(target)).toEqual(values(source));
    const identities = (cells: readonly Event[]) =>
      cells.flatMap((cell) => [cell.event, ...(cell.kind === "notes" ? cell.notes.map(({ note }) => note) : [])]);
    expect(identities(target)).toHaveLength(7);
    expect(new Set(identities(target)).size).toBe(7);
    expect(identities(target).filter((id) => identities(source).includes(id))).toEqual([]);
    expect(events(pasted.page, 2, 2)[0]).toEqual(
      withDescendingCandidateOnFirstString(events(before, 2, 2)[0], target[0]),
    );
    expect(events(pasted.page, 2, 3)).toEqual(events(before, 2, 3));
    expect(events(pasted.page, 2, 1)).toEqual(events(before, 2, 1));
    expect(pasted.page.score.parts[0]).toEqual(before.score.parts[0]);
    expect(pasted.page.score.measures).toEqual(before.score.measures);

    const undone = await window.change(window.shortcuts.undo);
    oneRevision(pasted.page, undone, "undone");
    expect(undone.page.score.parts).toEqual(before.score.parts);
    const redone = await window.change(window.shortcuts.redo);
    oneRevision(undone.page, redone, "redone");
    expect(redone.page.score.parts).toEqual(pasted.page.score.parts);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("copies a complete unselected chord as one event and replaces an occupied written rest only after acceptance", async () => {
  const window = await desk.open();
  try {
    await window.press("3", "ArrowDown", "4", "ArrowRight", "r", "ArrowRight");
    const before = (await window.change("5")).page;
    await clickFret(window, "4");
    const anchor = await window.text();
    expect(await scope(window).count()).toBe(0);
    const copied = await submit(
      window,
      before,
      {
        command: "copy",
        range: range(before, 1, 1, "0"),
        previous: null,
      },
      () => window.press(command(window, "c")),
    );
    const clipboard = `${copied.intent.session}:${copied.intent.operation}`;
    expect(copied.beatClipboard).toEqual({ token: clipboard, count: 1 });
    sameHistory(before, copied.page);
    expect(await window.text()).toBe(anchor);

    // Return the moving endpoint to its written rest anchor.
    await window.press("ArrowRight", "Shift+ArrowRight", "Shift+ArrowLeft");
    const restCaret = await window.text();
    const selection = await scope(window).innerText();
    expect(restCaret).toMatch(/^Bar 1, beat 2,.*rest/i);
    expect(selection).toContain("Selected beat 1.2");
    const target = {
      command: "paste",
      at: at(before, 1, 1, "1"),
      range: range(before, 1, 1, "1"),
      clipboard,
      replace: false,
    } as const;
    const dialog = window.page.getByRole("dialog", { name: "Replace selected beats?", exact: true });
    const paste = () => window.press(command(window, "v"));
    const proposed = await submit(window, before, target, async () => {
      await button(window, "Edit").click();
      await window.page.getByRole("menuitem", { name: "Paste", exact: true }).click();
    });
    expect(proposed.reply).toMatchObject({ result: "refused", refusal: { reason: "beatReplacementRequired" } });
    sameHistory(before, proposed.page);
    await dialog.waitFor();
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    await window.settle();
    expect(await dialog.count()).toBe(0);
    expect(await scope(window).innerText()).toContain("Selected beat 1.2");
    expect(await window.text()).toBe(restCaret);

    expect(await button(window, "Edit").evaluate((element) => document.activeElement === element)).toBe(true);
    await window.page.getByRole("application", { name: "Score", exact: true }).focus();
    await submit(window, before, target, paste);
    await dialog.waitFor();
    await window.press("Escape");
    expect(await dialog.count()).toBe(0);
    expect(await scope(window).innerText()).toContain("Selected beat 1.2");
    expect(await window.text()).toBe(restCaret);

    const askedAgain = await submit(window, before, target, paste);
    await dialog.waitFor();
    const replaced = await submit(window, before, { ...target, replace: true }, () =>
      dialog.getByRole("button", { name: "Replace contents", exact: true }).click(),
    );
    expect(replaced.intent.operation).not.toBe(askedAgain.intent.operation);
    oneRevision(before, replaced);
    const [opening, newChord, closing] = events(replaced.page, 1, 1);
    const [source, rest, neighbor] = events(before, 1, 1);
    if (!newChord || !source || !rest) throw new Error("Missing source chord or destination event.");
    if (source.kind !== "notes" || newChord.kind !== "notes") throw new Error("Missing chord tones.");
    // The identical attack that follows now offers a tie on each matching tone.
    expect(opening).toEqual({
      ...source,
      notes: source.notes.map((note) => {
        const match = newChord.notes.find((next) => next.stop?.string === note.stop?.string);
        if (!match) throw new Error("Missing the pasted tone for that string.");
        return { ...note, tieCandidate: match.note };
      }),
    });
    expect(closing).toEqual(neighbor);
    expect(newChord.event).not.toBe(rest.event);
    expect(values([newChord])).toEqual(values([source]).map((value) => ({ ...value, onset: "1" })));
    expect(await scope(window).count()).toBe(0);
    expect(await window.text()).toMatch(/^Bar 1, beat 2,/);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("a moved pointer holds editing chords until release and a fresh Delete clears the new range", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    await window.press("3", "Enter", "ArrowRight", "4", "Enter", "ArrowRight");
    const written = (await window.change("5", "Enter")).page;
    await clickFret(window, "3");
    const bars = await window.change(window.shortcuts.copyBars);
    expect(bars.page.clipboard).toBeTruthy();
    const copied = await submit(
      window,
      bars.page,
      { command: "copy", range: range(written, 1, 1, "0"), previous: null },
      () => window.press(command(window, "c")),
    );
    const clipboard = copied.beatClipboard?.token;
    expect(clipboard).toBeTruthy();
    await window.press("Shift+ArrowRight");
    await expect.poll(() => scope(window).innerText()).toContain("Selected beats 1.1–1.2");

    const sent: Intent[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const body = request.postDataJSON();
      if (body?.call === "submit") sent.push(body.intent);
    });
    const frets = await window.frets();
    const from = frets.find(({ text }) => text === "4");
    const to = frets.find(({ text }) => text === "5");
    if (!from || !to) throw new Error("Missing written drag endpoints.");
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 6 });
    const modifier = command(window, "").slice(0, -1);
    await page.keyboard.down(modifier);
    for (const key of ["x", "c", "v"]) await page.keyboard.press(key);
    await page.keyboard.up(modifier);
    await window.press("Delete", "Backspace", "i", "x", "Shift+p");
    await page.keyboard.down("Delete");
    await page.keyboard.down("Delete");
    await window.settle();
    expect(sent).toHaveLength(0);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["3", "4", "5"]);
    await expect.poll(() => scope(window).innerText()).toContain("Selected beats 1.1–1.2");

    await page.mouse.up();
    await page.keyboard.down("Delete");
    await page.keyboard.up("Delete");
    await window.settle();
    expect(sent).toHaveLength(0);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["3", "4", "5"]);
    await expect.poll(() => scope(window).innerText()).toContain("Selected beats 1.2–1.3");
    const cleared = await submit(window, copied.page, { command: "clear", range: range(written, 1, 1, "1", "2") }, () =>
      window.press("Delete"),
    );
    expect(sent).toHaveLength(1);
    oneRevision(copied.page, cleared);
    expect(cleared.beatClipboard).toEqual({ token: clipboard, count: 1 });
    expect(cleared.page.clipboard).toEqual(bars.page.clipboard);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["3"]);
    const undone = await window.change(window.shortcuts.undo);
    oneRevision(cleared.page, undone, "undone");
    expect(undone.page.score.parts).toEqual(written.score.parts);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test.each(["Delete", "Backspace"])("only plain %s clears selected beats", async (key) => {
  const window = await desk.open();
  const { page } = window;
  try {
    await window.press("3", "ArrowRight", "4", "ArrowRight");
    const before = (await window.change("5")).page;
    await clickFret(window, "3");
    await window.press("Shift+ArrowRight");
    const sent: Intent[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const body = request.postDataJSON();
      if (body?.call === "submit") sent.push(body.intent);
    });
    await window.press(`Shift+${key}`, `Alt+${key}`, `Control+Meta+${key}`);
    await page.keyboard.down("Shift");
    await page.keyboard.down(key);
    await page.keyboard.down(key);
    await page.keyboard.up(key);
    await page.keyboard.up("Shift");
    const sheet = page.getByRole("application", { name: "Score" });
    await sheet.dispatchEvent("keydown", { key, code: key, bubbles: true, isComposing: true });
    await sheet.dispatchEvent("keydown", { key, code: key, bubbles: true, repeat: true });
    await window.settle();
    expect(sent).toHaveLength(0);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["3", "4", "5"]);

    const changed = await submit(window, before, { command: "clear", range: range(before, 1, 1, "0", "1") }, () =>
      window.press(key),
    );
    oneRevision(before, changed);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["5"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("Delete and Cut keep written rests and replace only selected attacks in a reversed range", async () => {
  const window = await desk.open();
  try {
    await window.press("7", "ArrowRight", "3", "ArrowRight", "r", "ArrowRight");
    const before = (await window.change("5")).page;
    await window.goTo(2);
    const withNeighbor = (await window.change("6")).page;
    await clickFret(window, "5");
    await window.press("Shift+ArrowLeft", "Shift+ArrowLeft");
    const selected = range(withNeighbor, 1, 1, "1", "3");
    expect(selected).toEqual(range(before, 1, 1, "1", "3"));
    expect(await scope(window).innerText()).toContain("Selected beats 1.2–1.4");
    const cleared = await submit(window, withNeighbor, { command: "clear", range: selected }, () =>
      window.press("Delete"),
    );
    oneRevision(withNeighbor, cleared);
    const original = events(withNeighbor, 1, 1);
    const [left, first, rest, last] = original;
    if (left?.kind !== "notes" || first?.kind !== "notes" || !rest || !last)
      throw new Error("Missing original passage.");
    const [leftNote, ...siblings] = left.notes;
    const [firstNote] = first.notes;
    if (!leftNote || !firstNote) throw new Error("Missing the tones before the written rest.");
    const { transitionCandidate, ...leftFacts } = leftNote;
    expect(transitionCandidate).toEqual({ note: firstNote.note, ascending: false });
    const leftBesideRest = { ...left, notes: [leftFacts, ...siblings] };
    const remaining = events(cleared.page, 1, 1);
    expect(remaining).toEqual([
      leftBesideRest,
      expect.objectContaining({ kind: "rest", onset: "1", value: first.value }),
      rest,
      expect.objectContaining({ kind: "rest", onset: "3", value: last.value }),
    ]);
    expect(events(cleared.page, 1, 2)).toEqual(events(withNeighbor, 1, 2));
    expect(await scope(window).count()).toBe(0);
    expect(await window.text()).toMatch(/^Bar 1, beat 2,.*rest/i);
    const undone = await window.change(window.shortcuts.undo);
    oneRevision(cleared.page, undone, "undone");
    expect(undone.page.score.parts).toEqual(withNeighbor.score.parts);

    await clickFret(window, "5");
    await window.press("Shift+ArrowLeft", "Shift+ArrowLeft");
    const cut = await submit(window, undone.page, { command: "cut", range: selected, previous: null }, () =>
      window.press(command(window, "x")),
    );
    oneRevision(undone.page, cut);
    const clipboard = `${cut.intent.session}:${cut.intent.operation}`;
    expect(cut.beatClipboard).toEqual({ token: clipboard, count: 3 });
    expect(values(events(cut.page, 1, 1))).toEqual(values(remaining));
    expect(events(cut.page, 1, 1)[0]).toEqual(leftBesideRest);
    expect(events(cut.page, 1, 1)[2]).toEqual(original[2]);
    expect(events(cut.page, 1, 2)).toEqual(events(withNeighbor, 1, 2));

    await window.goTo(2);
    await window.press("ArrowRight");
    const pasted = await submit(
      window,
      cut.page,
      {
        command: "paste",
        at: at(cut.page, 1, 2, "1"),
        clipboard,
        replace: false,
      },
      () => window.press(command(window, "v")),
    );
    oneRevision(cut.page, pasted);
    const [neighbor, ...inserted] = events(pasted.page, 1, 2);
    expect(values(inserted)).toEqual(values(original.slice(1)));
    expect(neighbor).toEqual(withDescendingCandidateOnFirstString(events(cut.page, 1, 2)[0], inserted[0]));
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("applies chord and range techniques to every eligible tone while preserving event and note identities", async () => {
  const window = await desk.open();
  try {
    await window.press("3", "ArrowDown", "4", "ArrowRight", "r", "ArrowRight");
    const initial = (await window.change("5")).page;
    await clickFret(window, "4");
    const chord = range(initial, 1, 1, "0");
    const palm = (enabled: boolean) =>
      ({ command: "technique", range: chord, technique: "setPalmMute", enabled }) as const;
    const muted = await submit(window, initial, palm(true), () => window.press("Shift+p"));
    oneRevision(initial, muted);
    const opening = events(initial, 1, 1)[0];
    if (opening?.kind !== "notes") throw new Error("Missing chord.");
    expect(events(muted.page, 1, 1)).toEqual([
      { ...opening, notes: opening.notes.map((note) => ({ ...note, palmMute: true })) },
      ...events(initial, 1, 1).slice(1),
    ]);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, string 2:/);
    const unmuted = await submit(window, muted.page, palm(false), () => window.press("Shift+p"));
    expect(unmuted.page.score.parts).toEqual(initial.score.parts);

    await window.press("Shift+ArrowRight", "Shift+ArrowRight");
    const selection = range(initial, 1, 1, "0", "2");
    const exercise = async (
      before: Page,
      technique: "setLetRing" | "dead" | "tenuto",
      enabled: boolean,
      run: () => Promise<unknown>,
    ) => {
      const result = await submit(window, before, { command: "technique", range: selection, technique, enabled }, run);
      oneRevision(before, result);
      const marked = events(result.page, 1, 1);
      const expected = events(initial, 1, 1).map((cell) => ({
        ...cell,
        ...(cell.kind === "notes" && enabled
          ? {
              notes: cell.notes.map((note) =>
                technique === "setLetRing" ? { ...note, letRing: true } : { ...note, articulation: technique },
              ),
            }
          : {}),
      }));
      expect(marked).toEqual(expected);
      expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.3");
      expect(await window.text()).toMatch(/^Bar 1, beat 1, string 2:/);
      return result.page;
    };
    const ringing = await exercise(unmuted.page, "setLetRing", true, () => window.press("i"));
    const quiet = await exercise(ringing, "setLetRing", false, () => window.press("i"));
    const dead = await exercise(quiet, "dead", true, () => window.press("x"));
    const pitched = await exercise(dead, "dead", false, () => window.press("x"));
    await exercise(pitched, "tenuto", true, () => button(window, "Tenuto").click());
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("a conflicting mark refuses a range technique while the matching technique fills missing marks", async () => {
  const window = await desk.open();
  try {
    await window.press("3", "ArrowDown", "4", "ArrowRight", "5");
    await clickFret(window, "4");
    const [markRequest, { page: before }] = await Promise.all([
      window.page.waitForRequest(
        (request) => new URL(request.url()).pathname === "/session" && request.postDataJSON().call === "submit",
      ),
      window.change("i"),
    ]);
    expect(events(before, 1, 1)[0]).toMatchObject({
      kind: "notes",
      notes: [{ stop: { string: 1, fret: 3 } }, { stop: { string: 2, fret: 4 }, letRing: true }],
    });
    await window.press("Shift+ArrowRight");
    const caret = await window.text();
    const submits: string[] = [];
    window.page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON().call === "submit") {
        submits.push(request.postData() ?? "");
      }
    });
    expect(await button(window, "Palm mute").isDisabled()).toBe(true);
    await window.press("Shift+p");
    expect(submits).toEqual([]);
    expect(await window.text()).toBe(caret);
    expect(await scope(window).innerText()).toContain("Selected beats 1.1–1.2");
    expect(await scope(window).innerText()).toMatch(/conflict|clear.*mark/i);

    // Check the host independently of the disabled palette and keyboard admission.
    const client = markRequest.headers()["x-client"];
    if (!client) throw new Error("Missing session client.");
    const response = await window.page.request.post(markRequest.url(), {
      headers: { "x-client": client },
      data: {
        call: "submit",
        intent: {
          session: before.score.session,
          expected: before.score.revision,
          operation: randomUUID().replaceAll("-", ""),
          action: {
            do: "beats",
            passage: {
              command: "technique",
              range: range(before, 1, 1, "0", "1"),
              technique: "setPalmMute",
              enabled: true,
            },
          },
        },
        page: markRequest.postDataJSON().page,
      },
    });
    const { ok: attempt } = (await response.json()) as { ok: Submitted };
    refused(attempt.reply);
    sameHistory(before, attempt.page);

    const filled = await submit(
      window,
      before,
      { command: "technique", range: range(before, 1, 1, "0", "1"), technique: "setLetRing", enabled: true },
      () => window.press("i"),
    );
    oneRevision(before, filled);
    expect(events(filled.page, 1, 1)).toEqual(
      events(before, 1, 1).map((cell) =>
        cell.kind === "notes" ? { ...cell, notes: cell.notes.map((note) => ({ ...note, letRing: true })) } : cell,
      ),
    );
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
