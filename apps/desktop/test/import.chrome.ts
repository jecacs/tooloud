import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Request, Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportAccepted, ImportStatus, Page, PageRequest, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

const fixtures = fileURLToPath(new URL("../../../tests/fixtures/import/", import.meta.url));
const evidence = process.env.TOO_LOUD_IMPORT_EVIDENCE;

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

function calls(request: Request, name: string, path = "/session/import"): boolean {
  return new URL(request.url()).pathname === path && request.postDataJSON()?.call === name;
}

async function answerOf<T>(response: Response): Promise<T> {
  const answer = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in answer) throw new Error(answer.error.message);
  return answer.ok;
}

const reviewOf = (window: Window) => window.page.getByRole("region", { name: "Review score import" });
const declineOf = (window: Window) => reviewOf(window).getByRole("button", { name: "Decline", exact: true });
const acceptOf = (window: Window) => reviewOf(window).getByRole("button", { name: "Open imported score", exact: true });
const undoOf = (window: Window) => window.page.getByRole("button", { name: "Undo", exact: true });
const redoOf = (window: Window) => window.page.getByRole("button", { name: "Redo", exact: true });

async function chooseFile(window: Window, name: string, buffer?: Buffer): Promise<void> {
  const [chooser] = await Promise.all([
    window.page.waitForEvent("filechooser"),
    window.page.getByRole("button", { name: "Import score…", exact: true }).click(),
  ]);
  // The actual file input handles the choice. Playwright supplies a local fixture to the chooser.
  await chooser.setFiles(buffer ? { name, mimeType: "application/xml", buffer } : join(fixtures, name));
}

async function reviewFile(window: Window, name: string, buffer?: Buffer): Promise<void> {
  const recent: string[] = [];
  const remember = (request: Request, outcome: string) => {
    if (new URL(request.url()).pathname !== "/session/import") return;
    recent.push(`${request.postDataJSON()?.call}: ${outcome}`);
    if (recent.length > 12) recent.shift();
  };
  const responded = (response: Response) => remember(response.request(), `HTTP ${response.status()}`);
  const failed = (request: Request) => remember(request, request.failure()?.errorText ?? "request failed");
  window.page.on("response", responded);
  window.page.on("requestfailed", failed);
  try {
    await chooseFile(window, name, buffer);
    await reviewOf(window).getByText(name, { exact: true }).waitFor({ timeout: 15_000 });
    await expect.poll(() => declineOf(window).evaluate((button) => document.activeElement === button)).toBe(true);
  } catch (error) {
    const panel = await reviewOf(window)
      .allTextContents()
      .catch(() => []);
    throw new Error(
      `Could not review ${name}. Panel: ${panel.join(" ") || "(none)"}. ` +
        `Import traffic: ${recent.join(", ") || "(none)"}. Page complaints: ${window.complaints.join(", ") || "(none)"}.`,
      { cause: error },
    );
  } finally {
    window.page.off("response", responded);
    window.page.off("requestfailed", failed);
  }
}

async function screenshot(window: Window, name: string): Promise<void> {
  if (evidence) await window.page.screenshot({ path: join(evidence, name) });
}

const voiceOf = (page: Page) => page.score.parts[0]?.staves[0]?.bars[0]?.voices[0];

function notesOf(page: Page) {
  return voiceOf(page)?.cells.flatMap((cell) =>
    cell.kind === "notes" ? cell.notes.map((note) => ({ event: cell.event, onset: cell.onset, ...note })) : [],
  );
}

const writtenE = { step: "E", alteration: 0, octave: 5 };
const soundingE = { ...writtenE, octave: 4 };
const writtenFs = { step: "F", alteration: 1, octave: 5 };
const soundingFs = { ...writtenFs, octave: 4 };

async function acceptAndEdit(window: Window, before: Page): Promise<void> {
  const [accepted] = await Promise.all([
    window.page.waitForResponse((response) => calls(response.request(), "importAccept")),
    acceptOf(window).click(),
  ]);
  const { receipt, page } = await answerOf<ImportAccepted>(accepted);
  if (!page) throw new Error("import acceptance did not open a session");
  const { token, operation } = accepted.request().postDataJSON();
  expect(receipt).toEqual({ token, operation, session: page.score.session });
  expect(page.score.session).not.toBe(before.score.session);
  expect(page.score.revision).toBe("0");
  expect(page.lastOperation).toBeNull();
  expect([page.canUndo, page.canRedo]).toEqual([false, false]);
  expect(page.score.measureCount).toBe(1);
  expect(page.score.measures[0]?.meter).toEqual({ beats: 4, unit: 4 });
  expect(page.score.parts).toHaveLength(1);
  expect(page.score.parts[0]?.staves).toHaveLength(1);
  expect(page.score.parts[0]?.staves[0]?.bars[0]?.writtenKey).toBe(1);
  const instrument = page.score.parts[0]?.instrument;
  if (instrument?.kind !== "fretted") throw new Error("imported guitar has no tuning");
  expect(instrument.capo).toBe(0);
  expect(instrument.strings.map(({ midi }) => midi)).toEqual([64, 59, 55, 50, 45, 40]);
  expect(voiceOf(page)?.voice).toBe(1);
  expect(voiceOf(page)?.cells.map(({ kind, onset, value }) => [kind, onset, value])).toEqual(
    ["notes", "rest", "rest", "rest"].map((kind, index) => [
      kind,
      String(index),
      { base: "quarter", dots: 0, tuplet: null },
    ]),
  );
  const initial = notesOf(page);
  expect(initial).toHaveLength(1);
  const [note] = initial ?? [];
  if (!note) throw new Error("the imported note is missing");
  expect(note).toMatchObject({ midi: 64, written: writtenE, sounding: soundingE, stop: { string: 1, fret: 0 } });
  expect(note.note).not.toBe(notesOf(before)?.[0]?.note);
  expect(note.event).not.toBe(notesOf(before)?.[0]?.event);

  await reviewOf(window).waitFor({ state: "hidden" });
  await window.settle();
  expect(await undoOf(window).isDisabled()).toBe(true);
  expect(await redoOf(window).isDisabled()).toBe(true);
  expect(await window.hasFocus()).toBe(true);
  await expect.poll(async () => (await window.frets()).map(({ text }) => text)).toEqual(["0"]);
  const [head] = await window.heads();
  const [fret] = await window.frets();
  expect(head).toBeDefined();
  expect(fret).toBeDefined();

  // Begin on a rest so each actual ink hit has to reacquire the linked note.
  await window.press("ArrowRight");
  expect(await window.text()).toMatch(/beat 2.*rest/i);
  expect(await window.marks("selection")).toHaveLength(0);
  await window.click(head);
  expect(await window.text()).toContain("at E5: E5, sounds E4, string 1 fret 0");
  const linked = await window.marks("selection");
  expect(linked).toHaveLength(2);
  await window.press("ArrowRight");
  expect(await window.marks("selection")).toHaveLength(0);
  await window.click(fret);
  expect(await window.text()).toContain("string 1: E5, sounds E4, string 1 fret 0");
  expect(await window.marks("selection")).toEqual(linked);

  const changed = await window.change("2", "Enter");
  const undone = await window.change(window.shortcuts.undo);
  const redone = await window.change(window.shortcuts.redo);
  const raised = { ...note, midi: 66, written: writtenFs, sounding: soundingFs, stop: { string: 1, fret: 2 } };
  expect([changed, undone, redone].map(({ page }) => notesOf(page))).toEqual([[raised], [note], [raised]]);
  expect([changed, undone, redone].map(({ page }) => page.score.session)).toEqual(Array(3).fill(receipt.session));
  expect([changed, undone, redone].map(({ page }) => page.score.revision)).toEqual(["1", "2", "3"]);
  expect(
    [changed, undone, redone].map(({ reply }) => (reply.result === "done" ? reply.change.kind : reply.result)),
  ).toEqual(["edited", "undone", "redone"]);
  expect(await window.text()).toContain("F♯5, sounds F♯4, string 1 fret 2");
  expect(window.complaints).toEqual([]);
}

async function openEditedScore(window: Window) {
  const first = await window.change("5");
  await window.press("ArrowRight");
  const second = await window.change("7");
  const [undone, request] = await Promise.all([
    window.change(window.shortcuts.undo),
    window.page.waitForRequest((request) => calls(request, "submit", "/session")),
  ]);
  await window.click((await window.frets())[0]);
  expect(notesOf(first.page)).toHaveLength(1);
  expect(notesOf(second.page)).toHaveLength(2);
  expect(notesOf(undone.page)).toEqual(notesOf(first.page));
  const client = (await request.allHeaders())["x-client"];
  if (!client) throw new Error("the editor did not name its preview session");
  return { before: undone.page, first, second, client };
}

async function readOriginal(window: Window, client: string, page: Page): Promise<Page> {
  const target = page.stops[0];
  if (!target) throw new Error("the score has no start position");
  const request: PageRequest = {
    first: 1,
    count: 16,
    step: { base: "quarter", dots: 0, tuplet: null },
    staff: page.staff,
    voice: 1,
    caret: { measure: target.measure, onset: target.onset },
  };
  return window.page.evaluate(
    async ({ client, session, page }) => {
      const response = await fetch("/session", {
        method: "POST",
        headers: { "x-client": client },
        body: JSON.stringify({ call: "read", session, page }),
      });
      const answer = (await response.json()) as { ok: Page } | { error: { message: string } };
      if ("error" in answer) throw new Error(answer.error.message);
      return answer.ok;
    },
    { client, session: page.score.session, page: request },
  );
}

const history = (answer: Submitted) =>
  answer.reply.result === "done" ? answer.reply.change.kind : answer.reply.result;

test.each(["guitar.musicxml", "guitar.mxl"])("reviews %s before a linked staff and TAB edit", async (name) => {
  const window = await desk.open();
  try {
    const { before, first, second, client } = await openEditedScore(window);
    const prior = await readOriginal(window, client, before);
    const position = await window.text();
    const selection = await window.marks("selection");
    expect(selection).toHaveLength(2);
    expect([prior.canUndo, prior.canRedo]).toEqual([true, true]);

    await reviewFile(window, name);
    expect(await reviewOf(window).innerText()).toMatch(/replace.*unsaved|unsaved.*replace/is);
    expect(await acceptOf(window).isEnabled()).toBe(true);
    expect(await readOriginal(window, client, before)).toEqual(prior);
    expect(await window.text()).toBe(position);
    expect(await window.marks("selection")).toEqual(selection);
    await screenshot(window, `${name}-review.png`);

    await window.page.keyboard.press("Enter"); // The default action is Decline.
    await reviewOf(window).waitFor({ state: "hidden" });
    expect(await window.hasFocus()).toBe(true);
    expect(await readOriginal(window, client, before)).toEqual(prior);
    expect(await window.text()).toBe(position);
    expect(await window.marks("selection")).toEqual(selection);
    const undone = await window.change(window.shortcuts.undo);
    expect(history(undone)).toBe("undone");
    expect(notesOf(undone.page)).toEqual([]);
    const restored = await window.change(window.shortcuts.redo);
    expect(history(restored)).toBe("redone");
    expect(notesOf(restored.page)).toEqual(notesOf(first.page));
    const redone = await window.change(window.shortcuts.redo);
    expect(history(redone)).toBe("redone");
    expect(notesOf(redone.page)).toEqual(notesOf(second.page));
    expect(redone.page.score.session).toBe(before.score.session);

    await reviewFile(window, name);
    await acceptAndEdit(window, redone.page);
    await screenshot(window, `${name}-edited.png`);
  } finally {
    await window.page.close();
  }
});

test("the synthetic GP family file takes the same review and linked edit path", async () => {
  const window = await desk.open();
  try {
    const { page: before } = await window.change("5");
    await reviewFile(window, "s1-guitar-synthetic.gp");
    await acceptAndEdit(window, before);
  } finally {
    await window.page.close();
  }
});

test("an encoded GP tempo is visible in review and cannot open in the editor", async () => {
  const window = await desk.open();
  try {
    const { before, client } = await openEditedScore(window);
    const prior = await readOriginal(window, client, before);
    const selection = await window.marks("selection");
    await reviewFile(window, "s1-guitar-synthetic-tempo.gp");
    expect(await reviewOf(window).getByRole("list").innerText()).toMatch(/tempo/i);
    expect(await acceptOf(window).count()).toBe(0);
    await declineOf(window).click();
    await reviewOf(window).waitFor({ state: "hidden" });
    expect(await readOriginal(window, client, before)).toEqual(prior);
    expect(await window.marks("selection")).toEqual(selection);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("the musician can explicitly accept a reported page layout loss", async () => {
  const window = await desk.open();
  try {
    const { before, client } = await openEditedScore(window);
    const prior = await readOriginal(window, client, before);
    const original = await readFile(join(fixtures, "guitar.musicxml"), "utf8");
    const withLayout = original.replace("<attributes>", '<print new-page="yes"/><attributes>');
    await reviewFile(window, "guitar-with-page-break.musicxml", Buffer.from(withLayout));
    const review = reviewOf(window);
    expect(await review.getByText("0 blocking issues · 1 loss", { exact: true }).count()).toBe(1);
    expect(await review.getByRole("listitem").innerText()).toMatch(/Loss.*(page|layout)/i);
    expect(await readOriginal(window, client, before)).toEqual(prior);
    await acceptAndEdit(window, before);
  } finally {
    await window.page.close();
  }
});

test("a fatal issue after the diagnostic limit still blocks acceptance and appears in the review counts", async () => {
  const window = await desk.open();
  try {
    const { before, client } = await openEditedScore(window);
    const prior = await readOriginal(window, client, before);
    const plain = await readFile(join(fixtures, "guitar.musicxml"), "utf8");
    const damaged = plain
      .replace("<attributes>", `${"<print/>".repeat(101)}<attributes>`)
      .replace("<pitch><step>E</step>", "<pitch><step>E</step><alter>0.5</alter>");
    const name = "fractional-after-layout-losses.musicxml";
    await chooseFile(window, name, Buffer.from(damaged));
    const review = reviewOf(window);
    await review.getByText(name, { exact: true }).waitFor({ timeout: 15_000 });
    expect(await review.getByRole("listitem").count()).toBe(100);
    expect(await review.getByText("1 blocking issue · 101 losses", { exact: true }).count()).toBe(1);
    expect(
      await review.getByText("2 more diagnostics are included in the counts above.", { exact: true }).count(),
    ).toBe(1);
    expect(await acceptOf(window).count()).toBe(0);
    await declineOf(window).click();
    await review.waitFor({ state: "hidden" });
    expect(await readOriginal(window, client, before)).toEqual(prior);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test.each([
  { name: "guitar.mxl", malformed: false },
  { name: "truncated-guitar.musicxml", malformed: true },
])("a delayed first review cannot replace the second review for $name", async ({ name, malformed }) => {
  const window = await desk.open();
  let release = () => {};
  const delayed = new Promise<void>((resolve) => {
    release = resolve;
  });
  let held: Request | undefined;
  try {
    const { before, client } = await openEditedScore(window);
    const prior = await readOriginal(window, client, before);
    const selection = await window.marks("selection");
    await window.page.route("**/session/import", async (route) => {
      if (held || !calls(route.request(), "importStatus")) return route.continue();
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok?: ImportStatus };
      if (ok?.state === "review") {
        held = route.request();
        await delayed;
      }
      await route.fulfill({ response });
    });
    const [started] = await Promise.all([
      window.page.waitForResponse((response) => calls(response.request(), "importStart")),
      chooseFile(window, "guitar.musicxml"),
    ]);
    const original = await answerOf<{ token: string }>(started);
    await expect.poll(() => held?.postDataJSON()?.token, { timeout: 15_000 }).toBe(original.token);
    const truncated = malformed ? (await readFile(join(fixtures, "guitar.musicxml"))).subarray(0, -20) : undefined;
    await reviewFile(window, name, truncated);
    const delivered = window.page.waitForResponse((response) => response.request() === held);
    release();
    const first = await delivered;
    expect(await first.finished()).toBeNull();
    expect(first.request().postDataJSON()).toEqual({ call: "importStatus", token: original.token });
    expect(await answerOf<ImportStatus>(first)).toMatchObject({
      state: "review",
      report: { source: { displayName: "guitar.musicxml" } },
    });
    await window.settle();
    expect(await reviewOf(window).getByText(name, { exact: true }).isVisible()).toBe(true);
    expect(await reviewOf(window).getByText("guitar.musicxml", { exact: true }).count()).toBe(0);
    expect(await acceptOf(window).count()).toBe(malformed ? 0 : 1);
    await declineOf(window).click();
    await reviewOf(window).waitFor({ state: "hidden" });
    expect(await readOriginal(window, client, before)).toEqual(prior);
    expect(await window.marks("selection")).toEqual(selection);
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await window.page.close();
  }
});

test("cancel during upload prevents the late chunk from finishing or changing the open score", async () => {
  const window = await desk.open();
  let release = () => {};
  const delayed = new Promise<void>((resolve) => {
    release = resolve;
  });
  let held = false;
  let finished = 0;
  try {
    const { before, client } = await openEditedScore(window);
    const prior = await readOriginal(window, client, before);
    const selection = await window.marks("selection");
    await window.page.route("**/session/import", async (route) => {
      if (calls(route.request(), "importFinish")) finished += 1;
      if (calls(route.request(), "importChunk")) {
        held = true;
        await delayed;
      }
      await route.continue();
    });
    await chooseFile(window, "guitar.musicxml");
    await expect.poll(() => held).toBe(true);
    const [cancel] = await Promise.all([
      window.page.waitForResponse((response) => calls(response.request(), "importCancel")),
      reviewOf(window).getByRole("button", { name: "Cancel import", exact: true }).click(),
    ]);
    expect(await answerOf(cancel)).toBeNull();
    release();
    await window.settle();
    expect(finished).toBe(0);
    expect(await reviewOf(window).count()).toBe(0);
    expect(await readOriginal(window, client, before)).toEqual(prior);
    expect(await window.marks("selection")).toEqual(selection);
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await window.page.close();
  }
});

test("start and accept leave an unresolved fret digit with the musician", async () => {
  const window = await desk.open();
  try {
    const { before, client } = await openEditedScore(window);
    const prior = await readOriginal(window, client, before);
    const selection = await window.marks("selection");
    const callsMade: string[] = [];
    window.page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session/import") callsMade.push(request.postDataJSON().call);
    });
    const caret = window.page.locator(".caret.typing");
    const help = reviewOf(window).getByRole("alert");
    const score = window.page.getByRole("application", { name: "Score" });
    await window.press("2");
    expect(await caret.innerText()).toBe("2");
    await window.page.getByRole("button", { name: "Import score…", exact: true }).click();
    expect(await help.innerText()).toMatch(/finish or cancel the current input/i);
    expect(callsMade).toEqual([]);
    expect(await caret.innerText()).toBe("2");
    await reviewOf(window).getByRole("button", { name: "Close", exact: true }).click();
    await window.press("Escape");
    expect(await caret.count()).toBe(0);

    await reviewFile(window, "guitar.musicxml");
    await score.press("2");
    expect(await caret.innerText()).toBe("2");
    await acceptOf(window).click();
    expect(await help.innerText()).toMatch(/finish or cancel the current input/i);
    expect(callsMade).not.toContain("importAccept");
    expect(await caret.innerText()).toBe("2");
    await declineOf(window).click();
    await window.press("Escape");
    expect(await caret.count()).toBe(0);
    expect(await readOriginal(window, client, before)).toEqual(prior);
    expect(await window.marks("selection")).toEqual(selection);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("pre-import ink and its waiting layout cannot target the accepted session", async () => {
  const window = await desk.open({ path: "test/chrome/slow.html" });
  const requested = () => window.page.evaluate(() => globalThis.window.layouts.length);
  async function draw(index: number) {
    await window.page.evaluate((index) => {
      const finish = globalThis.window.layouts[index];
      if (!finish) throw new Error(`Layout ${index} was never requested.`);
      finish();
    }, index);
    await window.settle();
  }
  try {
    await expect.poll(requested).toBe(1);
    await draw(0);
    await window.press("ArrowRight", "ArrowDown", "ArrowDown", "ArrowDown");
    await window.change("5");
    await expect.poll(requested).toBe(2);
    await draw(1);
    const [oldFret] = await window.frets();
    expect(oldFret?.text).toBe("5");
    const { page: before } = await window.change("7");
    await expect.poll(requested).toBe(3);

    await reviewFile(window, "guitar.musicxml");
    const [response] = await Promise.all([
      window.page.waitForResponse((response) => calls(response.request(), "importAccept")),
      acceptOf(window).click(),
    ]);
    const accepted = await answerOf<ImportAccepted>(response);
    expect(accepted.page?.score.session).not.toBe(before.score.session);
    await reviewOf(window).waitFor({ state: "hidden" });
    await expect.poll(requested).toBe(4);
    expect(await window.frets()).toEqual([oldFret]);
    const start = await window.text();
    expect(start).toMatch(/beat 1, string 1: E5/);
    await window.click(oldFret);
    expect(await window.text()).toBe(start);

    await draw(3);
    const [newFret] = await window.frets();
    expect(newFret?.text).toBe("0");
    await draw(2);
    expect(await window.frets()).toEqual([newFret]);
    await window.click(newFret);
    const changed = await window.change("2", "Enter");
    expect(changed.page.score.session).toBe(accepted.receipt.session);
    expect(notesOf(changed.page)?.map(({ midi }) => midi)).toEqual([66]);
    await draw(4);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("a lost accept reply returns its receipt and later music without opening again", async () => {
  const window = await desk.open();
  try {
    const { page: before } = await window.change("5");
    await reviewFile(window, "guitar.musicxml");
    let committed: ImportAccepted | undefined;
    let later: Submitted | undefined;
    await window.page.route("**/session/import", async (route) => {
      if (committed || !calls(route.request(), "importAccept")) return route.continue();
      const request = route.request();
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok?: ImportAccepted };
      committed = ok;
      const page = committed?.page;
      const note = page && notesOf(page)?.[0];
      try {
        if (!page || !note) throw new Error("the first accept did not commit");
        // A later Rust edit must survive the retry of the original decision.
        const reply = await window.page.request.post(new URL("/session", request.url()).href, {
          headers: { "x-client": request.headers()["x-client"] ?? "" },
          data: {
            call: "submit",
            page: {
              first: 1,
              count: 16,
              step: { base: "quarter", dots: 0, tuplet: null },
              staff: page.staff,
              voice: 1,
            },
            intent: {
              session: page.score.session,
              expected: page.score.revision,
              operation: "e".repeat(32),
              action: { do: "edit", edits: [{ do: "changeFret", note: note.note, stop: { string: 1, fret: 5 } }] },
            },
          },
        });
        later = (await reply.json()).ok;
      } finally {
        // Deliver an incomplete response in place of the already committed receipt.
        await route.fulfill({ status: 200, json: {} });
      }
    });
    const retried = window.page.waitForResponse(async (response) => {
      return calls(response.request(), "importAccept") && !!(await response.json()).ok;
    });
    await acceptOf(window).click();
    const reply = await answerOf<ImportAccepted>(await retried);
    const changed = later;
    if (!changed) throw new Error("the later edit did not return a page");
    expect(history(changed)).toBe("edited");
    expect(reply.receipt).toEqual(committed?.receipt);
    expect(reply.receipt.session).not.toBe(before.score.session);
    expect(reply.page?.score).toEqual(changed.page.score);
    expect(reply.page?.score.revision).toBe("1");
    await reviewOf(window).waitFor({ state: "hidden" });
    await expect.poll(async () => (await window.frets()).map(({ text }) => text)).toEqual(["5"]);
    const undone = await window.change(window.shortcuts.undo);
    expect(notesOf(undone.page)).toEqual(committed?.page && notesOf(committed.page));
    expect(undone.page.canUndo).toBe(false);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
