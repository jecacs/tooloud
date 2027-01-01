import { spawn } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import type { Locator, Page, Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportAccepted, Page as ScorePage, Submitted } from "../src/session/protocol.ts";
import type { ScoreExportCall, ScoreExportFormat, ScoreExportResult } from "../src/session/score-export.ts";
import { Desk, type Window } from "./chrome.ts";
import { SESSION } from "./rust.ts";

let desk: Desk;
let root: string;
let denied: string;
const priorExports = process.env.TOO_LOUD_PREVIEW_EXPORTS;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  root = await mkdtemp(join(tmpdir(), "too-loud-score-export-"));
  denied = join(root, "ungranted");
  await mkdir(denied, { mode: 0o700 });
  // The actual Vite listener must strip this variable from its children.
  process.env.TOO_LOUD_PREVIEW_EXPORTS = denied;
  delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
  desk = await Desk.start();
});

afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (priorExports === undefined) delete process.env.TOO_LOUD_PREVIEW_EXPORTS;
    else process.env.TOO_LOUD_PREVIEW_EXPORTS = priorExports;
    if (priorLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = priorLibrary;
    if (root) await rm(root, { force: true, recursive: true });
  }
});

function gate() {
  let release!: () => void;
  const wait = new Promise<void>((ready) => {
    release = ready;
  });
  return { wait, release };
}

function session(directory: string, library?: string) {
  const env = { ...process.env, TOO_LOUD_PREVIEW_EXPORTS: directory, TOO_LOUD_PREVIEW_LIBRARY: library };
  const child = spawn(join(SESSION, "target/debug/session-stdio"), ["--preview-namespace", randomUUID()], {
    cwd: SESSION,
    env,
    stdio: ["pipe", "pipe", "inherit"],
  });
  const waiting: { resolve: (line: string) => void; reject: (error: Error) => void }[] = [];
  let ended: Error | undefined;
  const fail = (error: Error) => {
    ended = error;
    for (const { reject } of waiting.splice(0)) reject(error);
  };
  const closed = new Promise<void>((resolve) => {
    child.once("close", () => {
      fail(new Error("The test session closed."));
      resolve();
    });
  });
  child.on("error", fail);
  child.stdin.on("error", fail);
  createInterface({ input: child.stdout }).on("line", (line) => waiting.shift()?.resolve(line));
  return {
    ask(line: string) {
      return new Promise<string>((resolve, reject) => {
        if (ended) return reject(ended);
        waiting.push({ resolve, reject });
        child.stdin.write(`${line}\n`);
      });
    },
    close() {
      child.stdin.end();
      return closed;
    },
  };
}

type ExportFilter = (call: ScoreExportCall, forward: () => Promise<string>) => Promise<string | null>;

/** Only this Playwright page receives the private stdio route. Vite never receives the grant. */
async function openGranted(label: string, filter?: ExportFilter, library?: string) {
  const directory = join(root, label);
  await mkdir(directory, { mode: 0o700 });
  const window = await desk.open({ width: 1440, height: 900, scale: 2 });
  const { page } = window;
  let host = session(directory, library);
  const exports: ScoreExportCall[] = [];
  const traffic: string[] = [];
  page.once("close", () => void host.close());
  try {
    await page.route(/\/session(?:\/import)?$/u, async (route) => {
      const request = route.request();
      const call = request.postDataJSON();
      const body = request.postData();
      if (request.method() !== "POST" || !body) return route.abort();
      traffic.push(call.call);
      const serving = host;
      const forward = () => serving.ask(`${request.url().endsWith("/import") ? "import " : ""}${body}`);
      if (call.call === "scoreExport") exports.push(call);
      const answer = await (call.call === "scoreExport" && filter ? filter(call, forward) : forward());
      if (page.isClosed()) return;
      if (answer === null) await window.abortExpectedRequest(route);
      else await route.fulfill({ contentType: "application/json", body: answer });
    });
    await page.reload();
    await page.locator(".caret").waitFor();
    await window.settle();
    return {
      window,
      directory,
      exports,
      traffic,
      async restart() {
        await host.close();
        host = session(directory, library);
      },
      async close() {
        await page.close();
        await host.close();
      },
    };
  } catch (error) {
    await page.close();
    await host.close();
    throw error;
  }
}

const button = (where: Page | Locator, name: string) => where.getByRole("button", { name, exact: true });
const focused = (control: Locator) => control.evaluate((element) => element === document.activeElement);
const activeTab = (page: Page) => page.locator(".document-tab[aria-selected=true]");
const fact = (dialog: Locator, label: string) =>
  dialog
    .locator("dt", { hasText: new RegExp(`^${label}$`, "u") })
    .locator("..")
    .locator("dd");

async function showExport(window: Window) {
  const { page } = window;
  const inspector = page.getByRole("complementary", { name: "Inspector", exact: true });
  await inspector.getByRole("tab", { name: "Song", exact: true }).click();
  const opener = button(inspector.getByRole("tabpanel", { name: "Song", exact: true }), "Export score…");
  const dialog = page.getByRole("dialog", { name: "Export score", exact: true });
  const name = dialog.getByRole("textbox", { name: "File name", exact: true });
  return { opener, dialog, name };
}

async function requestExport(
  window: Window,
  action: "review" | "write" | "check" | "cancel",
  run: () => Promise<unknown>,
) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === "scoreExport" && request.action.do === action;
    }),
    run(),
  ]);
  return reply<ScoreExportResult>(response);
}

async function reply<T>(response: Response): Promise<T> {
  const body = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in body) throw new Error(body.error.message);
  return body.ok;
}

async function importExercise(window: Window, file: string) {
  const { page } = window;
  const fixture = new URL(`../../../tests/fixtures/import/${file}`, import.meta.url);
  await page.getByLabel("Score file", { exact: true }).setInputFiles(fileURLToPath(fixture));
  const [response] = await Promise.all([
    page.waitForResponse((response) => {
      return (
        new URL(response.url()).pathname === "/session/import" &&
        response.request().postDataJSON()?.call === "importAccept"
      );
    }),
    button(page, "Open imported score").click(),
  ]);
  const { receipt } = await reply<ImportAccepted>(response);
  await expect.poll(() => activeTab(page).getAttribute("data-document")).toBe(receipt.session);
  await window.settle();
  return receipt;
}

async function screenshot(page: Page, file: string) {
  const directory = process.env.TOO_LOUD_SCORE_EXPORT_SCREENSHOTS;
  if (directory) await page.screenshot({ path: join(directory, file) });
}

test("the ordinary Vite window cannot export even when its server has the development opt-in", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await importExercise(window, "guitar.musicxml");
    const { opener, dialog, name } = await showExport(window);
    await opener.click();
    await name.fill("No web export");
    const deniedReview = await requestExport(window, "review", () => button(dialog, "Review export").click());
    expect(deniedReview.kind).toBe("unavailable");
    await dialog.getByRole("alert").waitFor();
    expect(await dialog.getByRole("alert").innerText()).toMatch(/unavailable|configure|desktop|disabled|folder/i);
    expect(await button(dialog, "Export file").count()).toBe(0);
    expect(await readdir(denied)).toEqual([]);
    await screenshot(page, "vite-denied.png");
    await button(dialog, "Cancel").click();
    await expect.poll(() => focused(opener)).toBe(true);
  } finally {
    await page.close();
  }
});

test("a one-bar exercise exports both Rust files after explicit review and preserves the active score", async () => {
  const granted = await openGranted("both-formats");
  const { window, directory, exports, traffic } = granted;
  const { page } = window;
  try {
    const imported = await importExercise(window, "guitar.musicxml");
    const inactiveGuitar = page.getByRole("tab", { name: "Guitar", exact: true });
    await inactiveGuitar.hover();
    await button(page, "Save Guitar").click();
    const saveFeedback = page.getByText(/^Could not save Guitar\b/u);
    await saveFeedback.waitFor();
    const caret = await window.text();
    await window.press(window.shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    const { opener, dialog, name } = await showExport(window);
    const approve = button(dialog, "Export file");
    const review = button(dialog, "Review export");
    const refusal = page.getByText("Resolve or close the score export first.", { exact: true });
    const cases: readonly [ScoreExportFormat, string, string][] = [
      ["midi", "First exercise", "First exercise.mid"],
      ["musicXml", "Étude ouverte", "Étude ouverte.musicxml"],
    ];
    const before = traffic.filter((call) => call === "submit" || call === "project");
    for (const [index, [format, stem, fileName]] of cases.entries()) {
      await opener.press("Enter");
      await expect.poll(() => focused(name)).toBe(true);
      expect(await refusal.count()).toBe(0);
      await dialog.getByRole("combobox", { name: "Format", exact: true }).selectOption(format);
      await name.fill("../outside");
      expect(await review.isDisabled()).toBe(true);
      await name.fill("å".repeat(41));
      expect(await review.isDisabled()).toBe(true);
      await name.fill(stem);
      await page.keyboard.press("Enter");
      if (index === 0) {
        await page.keyboard.press("Control+Tab");
        await refusal.waitFor();
        await page.keyboard.press("Control+w");
        await page.evaluate(() => globalThis.dispatchEvent(new Event("tooloud-close-request")));
        expect(await refusal.count()).toBe(1);
        expect(await dialog.getByRole("alert").allTextContents()).toEqual(["Resolve or close the score export first."]);
        expect(await saveFeedback.count()).toBe(1);
        expect(await focused(name)).toBe(true);
      }
      expect(await activeTab(page).getAttribute("data-document")).toBe(imported.session);
      expect(await page.locator(".document-tab").count()).toBeGreaterThanOrEqual(2);
      expect(await page.locator(".document-tab").first().isDisabled()).toBe(true);
      expect(await page.locator(".save-project").isDisabled()).toBe(true);
      expect(exports).toHaveLength(2 * index);
      const ready = await requestExport(window, "review", () => review.click());
      if (ready.kind !== "ready") throw new Error(`Expected review, received ${ready.kind}.`);
      await approve.waitFor();
      expect(ready).toMatchObject({
        session: imported.session,
        format,
        stem,
        review: { fileName, folder: "previewExports", parts: 1, writtenBars: 1, performedBars: 1 },
      });
      expect(await fact(dialog, "Scope").innerText()).toBe(`Whole score · revision ${ready.revision}`);
      expect(await fact(dialog, "Folder").innerText()).toBe("Preview export folder");
      expect(await fact(dialog, "File").innerText()).toBe(fileName);
      expect(await fact(dialog, "Written bars").innerText()).toBe("1");
      expect(await fact(dialog, "Performed bars").innerText()).toBe("1");
      expect(await focused(approve)).toBe(false);
      await page.keyboard.press("Enter");
      await window.settle();
      expect(exports).toHaveLength(2 * index + 1);
      expect(await readdir(directory)).toEqual(cases.slice(0, index).map(([, , file]) => file));
      await screenshot(page, `review-${format}.png`);

      const written = await requestExport(window, "write", () => approve.press("Enter"));
      expect(written).toEqual({ ...ready, kind: "written" });
      expect(exports.at(-1)?.action).toEqual({ do: "write", review: ready.review });
      await button(dialog, "Done").waitFor();
      expect(await dialog.getByRole("status").innerText()).toContain("File exported");
      const bytes = await readFile(join(directory, fileName));
      expect(bytes.length).toBe(ready.review.bytes);
      expect(createHash("sha256").update(bytes).digest("hex")).toBe(ready.review.sha256);
      if (format === "midi") {
        expect(bytes.subarray(0, 14)).toEqual(Buffer.from("4d546864000000060001000201e0", "hex"));
        const note = bytes.indexOf(Buffer.from([0, 0x90, 64]), 14);
        expect(note).toBeGreaterThan(14);
        expect(bytes.subarray(note + 4, note + 8)).toEqual(Buffer.from([0x83, 0x60, 0x80, 64]));
        expect(bytes.subarray(-5)).toEqual(Buffer.from([0x8b, 0x20, 0xff, 0x2f, 0]));
      } else {
        const facts = await page.evaluate((source) => {
          const xml = new DOMParser().parseFromString(source, "application/xml");
          const text = (selector: string) => xml.querySelector(selector)?.textContent;
          return {
            measures: xml.querySelectorAll("part > measure").length,
            rests: xml.querySelectorAll("note > rest").length,
            step: text("pitch > step"),
            octave: text("pitch > octave"),
            transpose: text("transpose > octave-change"),
            string: text("technical > string"),
            fret: text("technical > fret"),
          };
        }, bytes.toString("utf8"));
        expect(facts).toEqual({
          measures: 1,
          rests: 3,
          step: "E",
          octave: "5",
          transpose: "-1",
          string: "1",
          fret: "0",
        });
      }
      await screenshot(page, `written-${format}.png`);
      await button(dialog, "Done").press("Enter");
      await expect.poll(() => focused(opener)).toBe(true);
      expect(await refusal.count()).toBe(0);
      expect(await saveFeedback.count()).toBe(1);
      expect(await window.text()).toBe(caret);
      expect(await activeTab(page).getAttribute("data-document")).toBe(imported.session);
      expect(await window.size()).toBe("125 %");
    }
    expect(traffic.filter((call) => call === "submit" || call === "project")).toEqual(before);
    expect((await readdir(directory)).sort()).toEqual(cases.map(([, , file]) => file).sort());
    expect(window.complaints).toEqual([]);
  } finally {
    await granted.close();
  }
});

test("the selected ghost chord member gets format-specific disclosures and real file receipts", async () => {
  const library = join(root, "ghost-projects");
  await mkdir(library, { mode: 0o700 });
  const granted = await openGranted("ghost-exports", undefined, library);
  const { window, directory, exports, traffic } = granted;
  const { page } = window;
  try {
    const notes = (score: ScorePage) =>
      score.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells.flatMap((cell) =>
        cell.kind === "notes" ? cell.notes : [],
      );
    await page.getByRole("application", { name: "Score", exact: true }).focus();
    expect((await window.change("0")).reply.result).toBe("done");
    const added = await window.change("ArrowDown", "0");
    expect(added.reply.result).toBe("done");
    const plain = notes(added.page);
    expect(plain).toMatchObject([
      { midi: 64, stop: { string: 1, fret: 0 } },
      { midi: 59, stop: { string: 2, fret: 0 } },
    ]);
    const frets = (await window.frets()).filter(({ text }) => text === "0").sort((a, b) => a.y - b.y);
    expect(frets).toHaveLength(2);
    await window.click(frets[1]);
    const [response] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "submit",
      ),
      button(page, "Ghost note").click(),
    ]);
    const marked = await reply<Submitted>(response);
    expect(marked.reply.result).toBe("done");
    expect(notes(marked.page)).toEqual([plain?.[0], { ...plain?.[1], articulation: "ghost" }]);
    await window.settle();
    const caret = await window.text();
    const before = traffic.filter((call) => call === "submit" || call === "project");
    const { opener, dialog, name } = await showExport(window);
    const cases = [
      {
        format: "midi",
        fileName: "Quiet chord.mid",
        code: "ghostNotationOmitted",
        message: "MIDI omits written ghost note signs. A separate ghost attack uses a lower velocity.",
      },
      {
        format: "musicXml",
        fileName: "Quiet chord.musicxml",
        code: "ghostPlaybackOmitted",
        message: "MusicXML marks ghost notes with parentheses. The file omits their quieter playback.",
      },
    ] as const;
    for (const [index, { format, fileName, code, message }] of cases.entries()) {
      await opener.click();
      await dialog.getByRole("combobox", { name: "Format", exact: true }).selectOption(format);
      await name.fill("Quiet chord");
      const approve = button(dialog, "Export file");
      expect(await approve.count()).toBe(0);
      const ready = await requestExport(window, "review", () => button(dialog, "Review export").click());
      if (ready.kind !== "ready") throw new Error(`Expected ghost export review, received ${ready.kind}.`);
      expect(ready.format).toBe(format);
      expect(ready.review.fileName).toBe(fileName);
      expect(ready.review.issues.filter(({ code }) => code.startsWith("ghost"))).toEqual([
        { code, message, count: 1, part: 1, bar: 1, voice: 1 },
      ]);
      const issues = dialog.getByRole("region", { name: "Changes in the exported file", exact: true });
      await issues.getByText(message, { exact: true }).waitFor();
      expect(await issues.getByText("1 occurrence · first in part 1, bar 1, voice 1", { exact: true }).count()).toBe(1);
      await approve.waitFor();
      expect(await approve.isEnabled()).toBe(true);
      expect(await focused(approve)).toBe(false);
      expect(await button(dialog, "Cancel").isEnabled()).toBe(true);
      expect(await readdir(directory)).toEqual(cases.slice(0, index).map(({ fileName }) => fileName));
      await screenshot(page, `ghost-review-${format}.png`);

      const written = await requestExport(window, "write", () => approve.click());
      expect(written).toEqual({ ...ready, kind: "written" });
      expect(exports.at(-1)?.action).toEqual({ do: "write", review: ready.review });
      const bytes = await readFile(join(directory, fileName));
      expect(bytes.length).toBe(ready.review.bytes);
      expect(createHash("sha256").update(bytes).digest("hex")).toBe(ready.review.sha256);
      if (format === "midi") {
        expect(bytes.subarray(0, 4).toString()).toBe("MThd");
        expect(bytes.includes(Buffer.from([0, 0x90, 64, 80]))).toBe(true);
        expect(bytes.includes(Buffer.from([0, 0x90, 59, 40]))).toBe(true);
      } else {
        const facts = await page.evaluate((source) => {
          const xml = new DOMParser().parseFromString(source, "application/xml");
          return [...xml.querySelectorAll("note:has(pitch)")].map((note) => ({
            step: note.querySelector("step")?.textContent,
            octave: note.querySelector("octave")?.textContent,
            string: note.querySelector("string")?.textContent,
            fret: note.querySelector("fret")?.textContent,
            chord: Boolean(note.querySelector("chord")),
            duration: note.querySelector("duration")?.textContent,
            head: note.querySelector("notehead[parentheses=yes]")?.textContent ?? null,
          }));
        }, bytes.toString("utf8"));
        expect(facts).toEqual([
          { step: "E", octave: "5", string: "1", fret: "0", chord: false, duration: "1", head: null },
          { step: "B", octave: "4", string: "2", fret: "0", chord: true, duration: "1", head: "normal" },
        ]);
      }
      const done = button(dialog, "Done");
      await done.waitFor();
      await screenshot(page, `ghost-written-${format}.png`);
      await done.click();
      await expect.poll(() => focused(opener)).toBe(true);
      expect(await window.text()).toBe(caret);
      expect(await activeTab(page).getAttribute("data-document")).toBe(marked.page.score.session);
    }
    expect(traffic.filter((call) => call === "submit" || call === "project")).toEqual(before);
    expect(await readdir(library)).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await granted.close();
  }
});

test("late collisions preserve an earlier file and refusals remain readable at narrow enlarged size", async () => {
  const granted = await openGranted("collision");
  const { directory, window } = granted;
  const { page } = window;
  try {
    await importExercise(window, "guitar.musicxml");
    const { opener, dialog, name } = await showExport(window);
    await opener.click();
    await name.fill("A taken name");
    const ready = await requestExport(window, "review", () => button(dialog, "Review export").click());
    expect(ready.kind).toBe("ready");
    const previous = join(directory, "A taken name.mid");
    await writeFile(previous, "previous file", { flag: "wx" });
    const collision = await requestExport(window, "write", () => button(dialog, "Export file").click());
    expect(collision.kind).toBe("failed");
    expect(await readFile(previous, "utf8")).toBe("previous file");
    expect(await readdir(directory)).toEqual(["A taken name.mid"]);
    await dialog.getByRole("alert").waitFor();
    expect(await dialog.getByRole("alert").innerText()).toMatch(/name|already|exist/i);
    expect(await fact(dialog, "Requested file").innerText()).toBe("A taken name.mid");
    expect(await button(dialog, "Export file").count()).toBe(0);
    await name.fill("A new name");
    const fresh = await requestExport(window, "review", () => button(dialog, "Review export").click());
    expect(fresh).toMatchObject({ kind: "ready", stem: "A new name" });
    expect(fresh.operation).not.toBe(ready.operation);
    await button(dialog, "Cancel").click();
    await dialog.waitFor({ state: "hidden" });

    await importExercise(window, "transitions/mixed-chain.gp");
    await opener.click();
    await name.fill("Mixed techniques");
    const blocked = await requestExport(window, "review", () => button(dialog, "Review export").click());
    if (blocked.kind !== "blocked") throw new Error(`Expected an export refusal, received ${blocked.kind}.`);
    const issues = dialog.getByRole("region", { name: "What needs attention" });
    await issues.waitFor();
    expect(blocked.issues).toHaveLength(4);
    expect(await issues.getByRole("listitem").count()).toBe(4);
    for (const issue of blocked.issues) {
      expect(await issues.getByText(issue.message, { exact: true }).count()).toBe(1);
    }
    expect(await readdir(directory)).toEqual(["A taken name.mid"]);

    await page.setViewportSize({ width: 320, height: 440 });
    await page.addStyleTag({ content: ":root { font-size: 19px }" });
    await window.settle();
    expect(
      await dialog.evaluate((node) => {
        const bounds = node.getBoundingClientRect();
        return (
          bounds.left >= 0 &&
          bounds.right <= innerWidth &&
          bounds.height <= innerHeight &&
          node.scrollWidth <= node.clientWidth
        );
      }),
    ).toBe(true);
    expect(await issues.evaluate((node) => node.scrollHeight > node.clientHeight)).toBe(true);
    await issues.focus();
    await issues.press("End");
    await expect.poll(() => issues.evaluate((node) => node.scrollTop)).toBeGreaterThan(0);
    await screenshot(page, "blocked-compact.png");
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "hidden" });
    await expect.poll(() => window.hasFocus()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await granted.close();
  }
});

test("cancelling while the actual ready response is held cannot revive its approval", async () => {
  const held = gate();
  const readyAtHost = gate();
  const granted = await openGranted("cancel-review", async (call, forward) => {
    const answer = await forward();
    if (call.action.do === "review") {
      expect(JSON.parse(answer).ok.kind).toBe("ready");
      readyAtHost.release();
      await held.wait;
    }
    return answer;
  });
  const { window, directory, exports } = granted;
  try {
    await importExercise(window, "guitar.musicxml");
    const { opener, dialog, name } = await showExport(window);
    await opener.click();
    await name.fill("Cancelled draft");
    await button(dialog, "Review export").click();
    await readyAtHost.wait;
    expect(await readdir(directory)).toEqual([]);
    expect(await dialog.getByRole("status").innerText()).toContain("Preparing");
    const cancelled = await requestExport(window, "cancel", () => dialog.press("Escape"));
    expect(cancelled.kind).toBe("cancelled");
    await dialog.waitFor({ state: "hidden" });
    held.release();
    await window.settle();
    expect(await dialog.count()).toBe(0);
    expect(exports.map(({ action }) => action.do)).toEqual(["review", "cancel"]);
    expect(exports[0]?.operation).toBe(cancelled.operation);
    expect(await readdir(directory)).toEqual([]);
    await expect.poll(() => focused(opener)).toBe(true);
  } finally {
    held.release();
    await granted.close();
  }
});

test("after a write response times out Check result recovers the receipt without another write", async () => {
  const held = gate();
  const writtenAtHost = gate();
  const granted = await openGranted("lost-reply", async (call, forward) => {
    const answer = await forward();
    if (call.action.do !== "write") return answer;
    expect(JSON.parse(answer).ok.kind).toBe("written");
    writtenAtHost.release();
    await held.wait;
    return answer;
  });
  const { window, directory, exports } = granted;
  const { page } = window;
  try {
    await importExercise(window, "guitar.musicxml");
    const { opener, dialog, name } = await showExport(window);
    await opener.click();
    await name.fill("Lost reply");
    await button(dialog, "Review export").click();
    await button(dialog, "Export file").click();
    await writtenAtHost.wait;
    expect(await dialog.getByRole("status").innerText()).toContain("Writing");
    expect(await button(dialog, "Cancel").count()).toBe(0);
    await page.keyboard.press("Escape");
    expect(await dialog.isVisible()).toBe(true);
    const final = join(directory, "Lost reply.mid");
    const original = await readFile(final);
    // A read-only check must report the original receipt without replacing the file.
    await writeFile(final, "edited elsewhere");
    const check = button(dialog, "Check result");
    await check.waitFor({ timeout: 15_000 });
    held.release();
    await window.settle();
    expect(await button(dialog, "Done").count()).toBe(0);
    const recovered = await requestExport(window, "check", () => check.click());
    expect(recovered).toMatchObject({ kind: "written", review: { bytes: original.length } });
    await button(dialog, "Done").waitFor();
    expect(await readFile(final, "utf8")).toBe("edited elsewhere");
    expect(exports.map(({ action }) => action.do)).toEqual(["review", "write", "check"]);
    await button(dialog, "Done").click();
    await expect.poll(() => focused(opener)).toBe(true);
  } finally {
    held.release();
    await granted.close();
  }
});

test("a still-ready check keeps approval blocked until the named resolution fences a queued write", async () => {
  const queued = gate();
  let delayed: Promise<string> | undefined;
  const granted = await openGranted("queued-write", async (call, forward) => {
    if (call.action.do !== "write") return forward();
    delayed = queued.wait.then(forward);
    void delayed.catch(() => {});
    return null;
  });
  const { window, directory, exports } = granted;
  try {
    await importExercise(window, "guitar.musicxml");
    const { opener, dialog, name } = await showExport(window);
    await opener.click();
    await name.fill("Queued write");
    await button(dialog, "Review export").click();
    await button(dialog, "Export file").click();
    const status = await requestExport(window, "check", () => button(dialog, "Check result").click());
    expect(status.kind).toBe("ready");
    await button(dialog, "Resolve without retry").waitFor();
    expect(await button(dialog, "Export file").count()).toBe(0);
    expect(await button(dialog, "Cancel").count()).toBe(0);
    expect(await readdir(directory)).toEqual([]);
    await screenshot(window.page, "write-unresolved.png");
    const fenced = await requestExport(window, "cancel", () => button(dialog, "Resolve without retry").click());
    expect(fenced.kind).toBe("cancelled");
    queued.release();
    if (!delayed) throw new Error("Missing the queued write.");
    expect(JSON.parse(await delayed).ok).toMatchObject({ kind: "cancelled", operation: fenced.operation });
    await dialog.getByRole("alert").waitFor();
    expect(await readdir(directory)).toEqual([]);
    expect(exports.map(({ action }) => action.do)).toEqual(["review", "write", "check", "cancel"]);
    expect(new Set(exports.map(({ operation }) => operation)).size).toBe(1);
    await button(dialog, "Cancel").click();
    await expect.poll(() => focused(opener)).toBe(true);
  } finally {
    queued.release();
    await granted.close();
  }
});

test("after a Host restart an unknown receipt has an acknowledged leave path", async () => {
  const granted = await openGranted("restarted-host", async (call, forward) => {
    const answer = await forward();
    return call.action.do === "write" ? null : answer;
  });
  const { window, directory, exports } = granted;
  try {
    await importExercise(window, "guitar.musicxml");
    const { opener, dialog, name } = await showExport(window);
    await opener.click();
    await name.fill("Before restart");
    await button(dialog, "Review export").click();
    await button(dialog, "Export file").click();
    await button(dialog, "Check result").waitFor();
    await granted.restart();
    const receipt = await requestExport(window, "check", () => button(dialog, "Check result").click());
    expect(receipt.kind).toBe("unknown");
    const leave = button(dialog, "Leave without confirmation");
    await leave.waitFor();
    expect(await leave.isDisabled()).toBe(true);
    await screenshot(window.page, "restart-unknown.png");
    await dialog.getByRole("checkbox", { name: /check the destination manually/i }).check();
    await leave.click();
    await dialog.waitFor({ state: "hidden" });
    expect(await readdir(directory)).toEqual(["Before restart.mid"]);
    expect(exports.map(({ action }) => action.do)).toEqual(["review", "write", "check"]);
    await expect.poll(() => window.hasFocus()).toBe(true);
    expect(await opener.isDisabled()).toBe(true);
    expect(await opener.getAttribute("title")).toMatch(/new app session/i);
  } finally {
    await granted.close();
  }
});
