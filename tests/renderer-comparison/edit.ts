/**
 * Drives the real editor through the first guitar bar with each candidate.
 * Run this separately from the product's browser checks.
 */
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { type Browser, chromium } from "playwright-core";
import { createServer } from "vite";
import type { Intent, Submitted } from "../../apps/desktop/src/session/protocol.ts";
import { type Point, Window } from "../../apps/desktop/test/chrome.ts";
import { shortcutsIn } from "../../apps/desktop/test/shortcuts.ts";
import type { RendererName } from "./page.ts";

const [folder] = process.argv.slice(2);
if (!folder) throw new Error("Name a folder for the edit trace and pictures.");
const out = resolve(folder);
const root = fileURLToPath(new URL("../../apps/desktop", import.meta.url));

/** Targets the actual SVG glyphs, independently of each adapter's hit map. */
async function ink(window: Window, name: RendererName, fret: number): Promise<readonly [Point, Point]> {
  if (name === "alphaTab") {
    const [heads, frets] = await Promise.all([window.heads(), window.frets()]);
    assert.deepEqual(
      frets.map(({ text }) => text),
      [String(fret)],
      "drawn TAB fret",
    );
    const [head] = heads;
    const [number] = frets;
    assert.ok(heads.length === 1 && head && number, "expected one drawn staff head and TAB fret");
    return [head, number];
  }
  const head = window.page.locator('.drawing [data-class="notehead"] > use');
  const number = window.page.locator('.drawing [data-class="tabGrp"] [data-class="note"] use');
  const center = async (target: typeof head) => {
    assert.equal(await target.count(), 1, `expected one glyph for ${target}`);
    const box = await target.boundingBox();
    assert.ok(box && box.width > 0 && box.height > 0, `no visible ink for ${target}`);
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  };
  return [await center(head), await center(number)];
}

async function linked(window: Window, name: RendererName, fret: number): Promise<void> {
  const marks = await window.marks("selection");
  assert.equal(marks.length, 2, "expected two linked selection marks");
  const [head, number] = await ink(window, name, fret);
  assert.ok(head.y < number.y, "staff head must be above the TAB fret");
  for (const [view, point] of [
    ["staff", head],
    ["TAB", number],
  ] as const) {
    const closest = Math.min(...marks.map((mark) => Math.hypot(point.x - mark.x, point.y - mark.y)));
    assert.ok(closest <= 4, `${view} selection is ${closest.toFixed(2)} CSS pixels from the drawn glyph`);
  }
}

async function exercise(browser: Browser, url: URL, name: RendererName) {
  const page = await browser.newPage({ viewport: { width: 1360, height: 820 }, deviceScaleFactor: 1 });
  const window = new Window(page, await shortcutsIn(page));
  const trace: { step: string; caret: string; revision?: string; note?: string; event?: string }[] = [];
  let step = "open the blank guitar score";
  try {
    await page.goto(new URL(`test/chrome/renderer-comparison.html?renderer=${name}`, url).href);
    await page.locator(".caret").waitFor({ state: "visible", timeout: 30_000 });
    const blank = await window.text();
    assert.equal(blank, "Bar 1, beat 1, string 1: empty");
    assert.ok(await window.hasFocus(), "the blank score did not take keyboard focus");
    assert.ok(await page.getByRole("button", { name: "Undo" }).isDisabled(), "the blank score has history");
    trace.push({ step, caret: blank });
    await page.screenshot({ path: join(out, `${name}-editor-blank.png`) });

    let identity: { note: string; event: string } | undefined;
    let revision: string | undefined;
    const { undo, redo } = window.shortcuts;
    const walk = [
      { step: "enter open E in TAB", keys: ["0"], written: "E5", sounding: "E4", midi: 64, string: 1, fret: 0 },
      { step: "change the fret", keys: ["2", "Enter"], written: "F♯5", sounding: "F♯4", midi: 66, string: 1, fret: 2 },
      {
        step: "change the string",
        keys: ["Alt+ArrowDown"],
        written: "F♯5",
        sounding: "F♯4",
        midi: 66,
        string: 2,
        fret: 7,
      },
      { step: "undo the string change", keys: [undo], written: "F♯5", sounding: "F♯4", midi: 66, string: 1, fret: 2 },
      { step: "redo the string change", keys: [redo], written: "F♯5", sounding: "F♯4", midi: 66, string: 2, fret: 7 },
    ];
    for (const expected of walk) {
      step = expected.step;
      const [response] = await Promise.all([
        page.waitForResponse(
          (response) =>
            new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "submit",
        ),
        window.press(...expected.keys),
      ]);
      const { intent } = response.request().postDataJSON() as { intent: Intent };
      const { ok } = (await response.json()) as { ok?: Submitted };
      assert.equal(ok?.reply.result, "done", JSON.stringify(ok));
      const score = ok?.page.score;
      assert.ok(score);
      assert.equal(intent.expected, revision ?? intent.expected);
      assert.equal(score.revision, String(BigInt(intent.expected) + 1n));
      revision = score.revision;

      const cells = score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells.filter((cell) => cell.kind !== "space");
      const [cell] = cells ?? [];
      assert.ok(cells?.length === 1 && cell?.kind === "notes", "expected one source event");
      const [note] = cell.notes;
      assert.ok(cell.notes.length === 1 && note, "expected one source note");
      assert.equal(cell.onset, "0");
      assert.deepEqual(cell.value, { base: "quarter", dots: 0, tuplet: null });
      assert.deepEqual(note.stop, { string: expected.string, fret: expected.fret });
      assert.equal(note.midi, expected.midi);
      identity ??= { note: note.note, event: cell.event };
      assert.deepEqual({ note: note.note, event: cell.event }, identity, "the source note and event must survive");

      const caret = await window.text();
      const pitch = `${expected.written}, sounds ${expected.sounding}`;
      assert.equal(
        caret,
        `Bar 1, beat 1, string ${expected.string}: ${pitch}, string ${expected.string} fret ${expected.fret}, quarter`,
      );
      assert.ok(await window.hasFocus(), "the score lost keyboard focus");
      await linked(window, name, expected.fret);
      trace.push({ step, caret, revision, ...identity });
    }

    const note = "F♯5, sounds F♯4, string 2 fret 7, quarter";
    const actions = [
      { view: "staff", target: 0, text: `Bar 1, beat 1, at F♯5: ${note}` },
      { view: "TAB", target: 1, text: `Bar 1, beat 1, string 2: ${note}` },
    ] as const;
    const edits: unknown[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") {
        edits.push(request.postDataJSON());
      }
    });
    for (const { view, target, text } of actions) {
      step = `click the drawn ${view} note from an empty beat`;
      await window.press("ArrowRight");
      assert.match(await window.text(), /^Bar 1, beat 2, .+: empty$/);
      assert.deepEqual(await window.marks("selection"), []);
      await window.click((await ink(window, name, 7))[target]);
      const caret = await window.text();
      assert.equal(caret, text);
      assert.ok(await window.hasFocus(), "the score lost keyboard focus");
      await linked(window, name, 7);
      assert.deepEqual(edits, [], "selecting music must not submit an edit");
      trace.push({ step, caret });
      await page.screenshot({ path: join(out, `${name}-editor-${view.toLowerCase()}-selection.png`) });
    }
    return { name, trace, complaints: window.complaints };
  } catch (error) {
    await page.screenshot({ path: join(out, `${name}-editor-failure.png`), timeout: 3000 }).catch(() => undefined);
    return { name, trace, failed: { step, message: String(error) }, complaints: window.complaints };
  } finally {
    await page.close();
  }
}

mkdirSync(out, { recursive: true });
const browser = await chromium.launch({
  channel: "chrome",
  args: ["--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1"],
});
try {
  const server = await createServer({
    root,
    server: { host: "127.0.0.1", port: 5300, strictPort: false },
    logLevel: "error",
  });
  try {
    await server.listen();
    const url = new URL(server.resolvedUrls?.local[0] ?? "");
    const results = [];
    for (const name of ["alphaTab", "verovio"] as const) results.push(await exercise(browser, url, name));
    const record = { chrome: browser.version(), platform: process.platform, arch: process.arch, results };
    writeFileSync(join(out, "editor-results.json"), `${JSON.stringify(record, null, 2)}\n`);
    console.log(JSON.stringify(record, null, 2));
    if (results.some(({ failed }) => failed)) process.exitCode = 1;
  } finally {
    await server.close();
  }
} finally {
  await browser.close();
}
