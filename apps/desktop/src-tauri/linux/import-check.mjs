// Runs against the release WebView and worker on the software-only KWin desktop.
// File selection uses WebDriver's file input command with real fixture paths.
// It exercises the app's File handling and Tauri IPC without driving a chooser.
//
// src-tauri/linux/headless.sh --software node src-tauri/linux/import-check.mjs
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { look, openApp } from "./webview.mjs";

assert.equal(process.env.TOO_LOUD_WEBVIEW_KEYS, "webdriver", "Run through headless.sh --software");
assert.equal(process.env.WAYLAND_DISPLAY, "outer");
for (const path of ["/dev/dri", "/dev/snd", "/dev/input"]) assert.equal(existsSync(path), false, path);

const INPUT = "input[aria-label='Score file']";
const REVIEW = "[aria-labelledby='import-heading']";
const FIXTURES = new URL("../../../../tests/fixtures/import/", import.meta.url);
const PAGE = {
  first: 1,
  count: 8,
  step: { base: "quarter", dots: 0, tuplet: null },
  staff: null,
  voice: 1,
  caret: null,
};

const say = (what, evidence) => console.log(`ok  ${what}`, JSON.stringify(evidence));
const caret = async (app) => (await look(app)).caret;
const page = (app) => app.page(() => window.importCheck.page);

function oneNote(page) {
  const cells = page.score.parts.flatMap(({ staves }) =>
    staves.flatMap(({ bars }) => bars.flatMap(({ voices }) => voices.flatMap(({ cells }) => cells))),
  );
  const events = cells.filter(({ kind }) => kind === "notes");
  assert.equal(events.length, 1, "there is one pitched event");
  const [{ event, notes }] = events;
  assert.equal(notes.length, 1, "there is one note on that event");
  const [{ note, midi, written, sounding, stop }] = notes;
  return { event, note, midi, written, sounding, stop };
}

/** Observe actual Tauri callback values while the component drives the native port. */
async function observe(app) {
  await app.page(() => {
    const callbacks = window.__TAURI_INTERNALS__.callbacks;
    const set = callbacks.set.bind(callbacks);
    window.importCheck = {};
    callbacks.set = (id, callback) =>
      set(id, (answer) => {
        if (answer?.score?.session) window.importCheck.page = answer;
        if (answer?.page?.score?.session) window.importCheck.page = answer.page;
        if (answer?.receipt?.token) window.importCheck.receipt = answer.receipt;
        if (answer?.state === "review") window.importCheck.report = answer.report;
        return callback(answer);
      });
  });
}

async function invoke(app, command, body) {
  return app.page(
    async (command, call) =>
      window.__TAURI_INTERNALS__.invoke(command, { call }).then(
        (ok) => ({ ok }),
        (error) => ({ error }),
      ),
    command,
    body,
  );
}

const links = async (app) => (await look(app)).marks;

/** A click targets actual painted SVG glyphs, independently of the hit map. */
async function ink(app) {
  return app.page(() =>
    [...document.querySelectorAll(".drawing text")]
      .filter(
        (text) =>
          /^[\uE0A2-\uE0A4\uE0A9]$/.test(text.textContent) ||
          (text.textContent === "0" && text.style.dominantBaseline === "middle"),
      )
      .map((text) => {
        const transform = text.getScreenCTM();
        const head = text.getStartPositionOfChar(0).matrixTransform(transform);
        const end = text.getEndPositionOfChar(0).matrixTransform(transform);
        return { x: (head.x + end.x) / 2, y: head.y, text: text.textContent };
      })
      .sort((one, other) => one.y - other.y),
  );
}

async function clickButton(app, words) {
  const point = await app.page((words) => {
    const button = [...document.querySelectorAll("button")].find((button) => button.textContent.trim() === words);
    if (!button || button.disabled) return null;
    const { x, y, width, height } = button.getBoundingClientRect();
    return { x: x + width / 2, y: y + height / 2 };
  }, words);
  assert.ok(point, `Could not use ${words}`);
  await app.click(point.x, point.y);
}

async function review(app, file, format) {
  const path = fileURLToPath(new URL(file, FIXTURES));
  await app.selectFile(INPUT, path);
  await app.until((selector) => document.querySelector(selector)?.textContent.includes("Open imported score"), REVIEW);
  const { report, words, focus } = await app.page(
    (selector) => ({
      report: window.importCheck.report,
      words: document.querySelector(selector).textContent,
      focus: document.activeElement?.textContent?.trim(),
    }),
    REVIEW,
  );
  assert.equal(report.source.format, format);
  assert.equal(report.source.displayName, file);
  assert.equal(report.editable, true);
  assert.equal(report.fatal, 0);
  assert.match(words, /replac/i);
  assert.equal(focus, "Decline");
}

async function controls(app, previous) {
  const { session, revision } = previous.score;
  const size = 64 * 1024 + 1;
  const start = () => invoke(app, "import_start", { session, revision, name: "guitar.musicxml", size });
  const { ok: first } = await start();
  assert.ok(first?.token);
  const large = Buffer.alloc(size).toString("base64");
  const { error } = await invoke(app, "import_chunk", { token: first.token, offset: 0, data: large });
  assert.equal(error.reason, "badImportChunk");
  const second = (await start()).ok;
  assert.notEqual(first.token, second.token);
  assert.equal((await invoke(app, "import_status", { token: first.token })).error.reason, "staleImport");
  const ended = await invoke(app, "import_cancel", { token: second.token });
  assert.ok(Object.hasOwn(ended, "ok"));
  assert.equal((await invoke(app, "import_status", { token: second.token })).error.reason, "staleImport");
  const { error: noPath } = await invoke(app, "import_start", {
    session,
    revision,
    name: "guitar.musicxml",
    size,
    path: "not-an-import-argument",
  });
  assert.match(String(noPath), /unknown field|invalid args/);
  for (const command of ["import_path", "plugin:fs|read_file", "plugin:shell|execute"]) {
    assert.match(String((await invoke(app, command, {})).error), /not allowed/);
  }
  const now = (await invoke(app, "read", { session, page: PAGE })).ok;
  assert.deepEqual(oneNote(now), oneNote(previous));
  assert.deepEqual([now.score.revision, now.canUndo, now.canRedo], [revision, true, true]);
  say("native oversized chunk, stale token, cancellation, path and permission refusals kept the score", {
    session,
    revision,
  });
}

async function cleaned() {
  const owned =
    /^(?:(?:too-loud|import-worker|WebKitWebDriver|WebKitWebProces|WebKitNetworkPr|WebKitGPUProces)\s|node\s+\/usr\/bin\/node --jitless .*\/read-gp\.mjs )/;
  for (let tries = 0; ; tries += 1) {
    const processes = execFileSync("ps", ["-eo", "comm=,args="], { encoding: "utf8" }).split("\n");
    const left = processes.filter((command) => owned.test(command));
    if (left.length === 0) return;
    assert.ok(tries < 100, `The isolated editor or its worker stayed: ${left.join(", ")}`);
    await wait(50);
  }
}

for (const [file, format] of [
  ["guitar.musicxml", "musicXml"],
  ["guitar.mxl", "mxl"],
  ["s1-guitar-synthetic.gp", "gpFamily"],
]) {
  const app = await openApp();
  try {
    await observe(app);
    await app.type("7", "5", "3", "Ctrl+Z");
    const prior = await page(app);
    const selected = await caret(app);
    assert.equal(oneNote(prior).stop.fret, 5);
    assert.deepEqual([prior.canUndo, prior.canRedo, await links(app)], [true, true, 2]);
    if (format === "musicXml") await controls(app, prior);

    await review(app, file, format);
    assert.equal(await caret(app), selected);
    assert.equal(await links(app), 2);
    if (process.env.PICTURE_DIR) await app.screenshot(join(process.env.PICTURE_DIR, `${format}-review.png`));
    await app.type("Enter"); // The default decision is Decline.
    await app.until((selector) => !document.querySelector(selector), REVIEW);
    assert.equal(await caret(app), selected);
    assert.equal(await links(app), 2);
    await app.type("Ctrl+Z");
    const earlier = await page(app);
    await app.type("Ctrl+Y");
    const restored = await page(app);
    await app.type("Ctrl+Y");
    const later = await page(app);
    for (const [step, fret] of [
      [earlier, 7],
      [restored, 5],
      [later, 3],
    ]) {
      assert.equal(step.score.session, prior.score.session);
      const { note, event, stop } = oneNote(step);
      assert.deepEqual({ note, event }, { note: oneNote(prior).note, event: oneNote(prior).event });
      assert.equal(stop.fret, fret);
    }

    await review(app, file, format);
    await clickButton(app, "Open imported score");
    await app.until(() => document.querySelector("#caret-text").textContent.includes("string 1 fret 0"));
    const opened = await page(app);
    assert.notEqual(opened.score.session, prior.score.session);
    assert.deepEqual([opened.score.measureCount, opened.canUndo, opened.canRedo], [1, false, false]);
    const before = oneNote(opened);
    const receipt = await app.page(() => window.importCheck.receipt);
    assert.equal(receipt.session, opened.score.session);

    const glyphs = await ink(app);
    assert.equal(glyphs.length, 2, "one painted staff head and TAB number");
    assert.equal(glyphs[1].text, "0");
    for (const [glyph, position] of [
      [glyphs[0], "at E5"],
      [glyphs[1], "string 1"],
    ]) {
      await app.type("Right");
      assert.match(await caret(app), /quarter rest/);
      assert.equal(await links(app), 0);
      await app.click(glyph.x, glyph.y);
      assert.equal(await caret(app), `Bar 1, beat 1, ${position}: E5, sounds E4, string 1 fret 0, quarter`);
      assert.equal(await links(app), 2);
      assert.equal((await page(app)).score.revision, opened.score.revision);
    }

    await app.type("2", "Enter");
    const changed = await page(app);
    await app.type("Ctrl+Z");
    const undone = await page(app);
    await app.type("Ctrl+Y");
    const redone = await page(app);
    const notes = [before, ...[changed, undone, redone].map(oneNote)];
    assert.deepEqual(
      notes.map(({ midi }) => midi),
      [64, 66, 64, 66],
    );
    for (const [index, note] of notes.entries()) {
      const fret = index % 2 === 0 ? 0 : 2;
      const alteration = fret === 0 ? 0 : 1;
      const step = fret === 0 ? "E" : "F";
      assert.deepEqual(note, {
        event: before.event,
        note: before.note,
        midi: fret === 0 ? 64 : 66,
        written: { step, alteration, octave: 5 },
        sounding: { step, alteration, octave: 4 },
        stop: { string: 1, fret },
      });
    }
    assert.deepEqual([undone.canUndo, undone.canRedo, redone.canUndo, redone.canRedo], [false, true, true, false]);
    const decision = { token: receipt.token, operation: receipt.operation };
    const retry = (await invoke(app, "import_accept", decision)).ok;
    assert.deepEqual(retry.receipt, receipt);
    assert.equal(retry.page.score.revision, redone.score.revision);
    assert.deepEqual(oneNote(retry.page), notes.at(-1));
    assert.equal((await invoke(app, "import_cancel", { token: receipt.token })).error.reason, "importAccepted");
    if (process.env.PICTURE_DIR) await app.screenshot(join(process.env.PICTURE_DIR, `${format}-redone.png`));
    say(`${file} on the native WebView`, { prior: prior.score.session, receipt, notes });
  } finally {
    await app.end();
    await cleaned();
  }
}
const temporary = await mkdtemp(join(tmpdir(), "too-loud-native-import-"));
try {
  const source = await readFile(new URL("guitar.musicxml", FIXTURES), "utf8");
  assert.match(source, /<\/attributes>/);
  const path = join(temporary, "guitar-with-tempo.musicxml");
  await writeFile(path, source.replace("</attributes>", '</attributes><sound tempo="90"/>'));
  const app = await openApp();
  try {
    await observe(app);
    await app.type("7");
    const previous = await page(app);
    const selected = await caret(app);
    await app.selectFile(INPUT, path);
    await app.until(() => window.importCheck.report);
    await app.until((selector) => document.querySelector(selector)?.textContent.includes("Decline"), REVIEW);
    const { report, words } = await app.page(
      (selector) => ({ report: window.importCheck.report, words: document.querySelector(selector).textContent }),
      REVIEW,
    );
    assert.equal(report.editable, false);
    assert.equal(report.fatal, 0);
    assert.ok(report.diagnostics.some(({ code }) => code === "tempoDisplay"));
    assert.match(words, /Loss.*tempo/i);
    assert.doesNotMatch(words, /Open imported score/);
    await app.type("Enter");
    assert.equal(await caret(app), selected);
    assert.deepEqual(oneNote(await page(app)), oneNote(previous));
    say("explicit source tempo remains review-only in the native editor", report.diagnostics);
  } finally {
    await app.end();
    await cleaned();
  }
} finally {
  await rm(temporary, { recursive: true, force: true });
}
say("no editor, WebKit driver, WebKit helper or parser process remained", {});
