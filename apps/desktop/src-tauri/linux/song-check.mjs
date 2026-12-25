// Run through headless.sh --software against a fresh unbundled release.
// WebDriver assigns the original fixture and observes real native session replies.
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { look, openApp } from "./webview.mjs";

assert.equal(process.env.TOO_LOUD_WEBVIEW_KEYS, "webdriver", "Run through headless.sh --software");
assert.equal(process.env.XDG_RUNTIME_DIR, "/run/too-loud");
assert.equal(process.env.WAYLAND_DISPLAY, "outer");
for (const path of ["/dev/dri", "/dev/snd", "/dev/input"]) assert.equal(existsSync(path), false, path);

const fixture = fileURLToPath(new URL("../../../../tests/fixtures/import/guitar.musicxml", import.meta.url));
const root = await mkdtemp(join(tmpdir(), "too-loud-native-song-"));
const previousDataHome = process.env.XDG_DATA_HOME;
process.env.XDG_DATA_HOME = root;

async function observe(app) {
  await app.page(() => {
    const callbacks = window.__TAURI_INTERNALS__.callbacks;
    const set = callbacks.set.bind(callbacks);
    window.songCheck = {};
    callbacks.set = (id, callback) =>
      set(id, (answer) => {
        if (answer?.score?.session) window.songCheck.page = answer;
        if (answer?.page?.score?.session) window.songCheck.page = answer.page;
        if (answer?.kind === "saved") window.songCheck.saved = answer;
        return callback(answer);
      });
  });
}

async function clickButton(app, name) {
  const box = await app.page((name) => {
    const button = [...document.querySelectorAll("button")].find((item) =>
      [item.textContent?.trim(), item.getAttribute("aria-label")].some((text) => text?.startsWith(name)),
    );
    if (!button || button.disabled) return null;
    const { x, y, width, height } = button.getBoundingClientRect();
    return { x: x + width / 2, y: y + height / 2 };
  }, name);
  assert.ok(box, `Could not use ${name}`);
  await app.click(box.x, box.y);
}

async function notePage(app) {
  const page = await app.page(() => window.songCheck.page);
  const cells = page.score.parts[0].staves[0].bars[0].voices[0].cells;
  const events = cells.filter(({ kind }) => kind === "notes");
  assert.equal(events.length, 1);
  assert.equal(events[0].notes.length, 1);
  return { page, note: events[0].notes[0] };
}

async function preview(app, { session, revision }, key) {
  // Prepare through the same command as Play without opening any audio context
  // in the software-only window.
  const plan = await app.page((call) => window.__TAURI_INTERNALS__.invoke("preview", { call }), {
    session,
    revision,
    rate: 48000,
  });
  assert.equal(plan.session, session);
  assert.equal(plan.revision, revision);
  assert.equal(plan.endFrame, 96000);
  assert.equal(plan.holds.length, 1);
  assert.deepEqual(
    plan.holds.map(({ key, start, end }) => [key, start, end]),
    [[key, 0, 24000]],
  );
}

async function end(app) {
  try {
    await app.end();
  } finally {
    for (let tries = 0; existsSync(`/proc/${app.driverPid}`); tries += 1) {
      assert.ok(tries < 100, "The isolated WebDriver remained after the check closed it");
      await wait(20);
    }
  }
}

async function list(app) {
  await clickButton(app, "Project library,");
  await app.until(() =>
    [...document.querySelectorAll(".project-panel button")].some((button) => button.textContent === "Open Project 1"),
  );
}

let source;
try {
  const app = await openApp();
  try {
    await observe(app);
    await app.selectFile("input[aria-label='Score file']", fixture);
    await app.until(() => document.querySelector(".import-review")?.textContent.includes("Open imported score"));
    await clickButton(app, "Open imported score");
    await app.until(() => document.querySelector("#caret-text")?.textContent.includes("string 1 fret 0"));
    source = await notePage(app);
    await preview(app, source.page.score, 64);

    await app.type("Right");
    const fret = await app.page(() => {
      const glyph = [...document.querySelectorAll(".drawing text")].find(
        (text) => text.textContent === "0" && text.style.dominantBaseline === "middle",
      );
      if (!glyph) return null;
      const transform = glyph.getScreenCTM();
      const start = glyph.getStartPositionOfChar(0).matrixTransform(transform);
      const end = glyph.getEndPositionOfChar(0).matrixTransform(transform);
      return { x: (start.x + end.x) / 2, y: start.y };
    });
    assert.ok(fret);
    await app.click(fret.x, fret.y);
    assert.equal((await look(app)).marks, 2);
    await app.type("2", "Enter");
    const edited = await notePage(app);
    assert.equal(edited.note.note, source.note.note);
    assert.equal(edited.note.midi, 66);
    assert.deepEqual(edited.note.written, { step: "F", alteration: 1, octave: 5 });
    assert.deepEqual(edited.note.sounding, { step: "F", alteration: 1, octave: 4 });
    assert.deepEqual(edited.note.stop, { string: 1, fret: 2 });
    assert.equal((await look(app)).marks, 2);
    await preview(app, edited.page.score, 66);
    await app.type("Ctrl+s");
    await app.until(() => Boolean(window.songCheck.saved));
    const saved = await app.page(() => window.songCheck.saved);
    assert.deepEqual(saved.project, { id: "1", dirty: false });
    assert.match(saved.version, /^[0-9a-f]{48}$/);
    assert.equal((await look(app)).focus, "sheet");
    await app.closeWindow(AbortSignal.timeout(2000));
    console.log("ok  native import, linked edit, MIDI 64 to 66, keyboard Save and clean window close");
  } finally {
    await end(app);
  }

  const appAfterRestart = await openApp();
  try {
    await observe(appAfterRestart);
    await list(appAfterRestart);
    await clickButton(appAfterRestart, "Open Project 1");
    await appAfterRestart.until(() => window.songCheck.page?.project?.id === "1");
    const reopened = await notePage(appAfterRestart);
    assert.equal(reopened.note.midi, 66);
    assert.deepEqual(reopened.note.stop, { string: 1, fret: 2 });
    assert.notEqual(reopened.page.score.session, source.page.score.session);
    assert.notEqual(reopened.note.note, source.note.note);
    assert.deepEqual([reopened.page.canUndo, reopened.page.canRedo], [false, false]);
    await preview(appAfterRestart, reopened.page.score, 66);
    assert.equal((await look(appAfterRestart)).focus, "sheet");

    await appAfterRestart.type("4");
    assert.equal((await notePage(appAfterRestart)).note.midi, 68);
    await appAfterRestart.closeWindow(AbortSignal.timeout(1500)).catch((error) => {
      // A prevented close can leave WebDriver's DELETE waiting for the window.
      if (error.name !== "TimeoutError") throw error;
    });
    await appAfterRestart.until(() => document.querySelector(".project-dialog[open]"));
    await clickButton(appAfterRestart, "Cancel");
    assert.equal((await notePage(appAfterRestart)).note.midi, 68);
    await list(appAfterRestart);
    await clickButton(appAfterRestart, "Close project…");
    await clickButton(appAfterRestart, "Discard and Close");
    await appAfterRestart.until(() => document.querySelector(".song-feedback")?.textContent.includes("Project closed"));
    assert.equal((await look(appAfterRestart)).focus, "sheet");
    await appAfterRestart.closeWindow(AbortSignal.timeout(2000));
    console.log(
      "ok  fresh native session restored MIDI 66 and empty history, then dirty close offered Cancel and Discard",
    );
  } finally {
    await end(appAfterRestart);
  }
} finally {
  if (previousDataHome === undefined) delete process.env.XDG_DATA_HOME;
  else process.env.XDG_DATA_HOME = previousDataHome;
  await rm(root, { recursive: true, force: true });
}
