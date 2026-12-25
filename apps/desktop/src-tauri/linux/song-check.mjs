// Run through headless.sh --software against a fresh unbundled release.
// WebDriver assigns the original fixture and observes real native session replies.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { existsSync, lstatSync, readdirSync, readFileSync, readlinkSync, realpathSync } from "node:fs";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { join } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { look, openApp, PROGRAM } from "./webview.mjs";

function requireIsolatedDisplay() {
  const runtime = "/run/too-loud";
  assert.equal(process.env.TOO_LOUD_WEBVIEW_KEYS, "webdriver", "Run through headless.sh --software");
  assert.equal(process.env.XDG_RUNTIME_DIR, runtime);
  assert.equal(process.env.WAYLAND_DISPLAY, "outer");
  assert.equal(process.env.WAYLAND_SOCKET, undefined);
  assert.equal(process.env.GDK_BACKEND, "x11");
  assert.equal(process.env.XAUTHORITY, undefined);
  assert.equal(process.env.LIBGL_ALWAYS_SOFTWARE, "1");
  assert.equal(process.env.WEBKIT_DISABLE_DMABUF_RENDERER, "1");
  for (const path of ["/dev/dri", "/dev/snd", "/dev/input"]) {
    assert.equal(lstatSync(path, { throwIfNoEntry: false }), undefined, path);
  }
  const uid = process.getuid();
  const directory = lstatSync(runtime);
  assert.ok(directory.isDirectory() && directory.uid === uid && (directory.mode & 0o777) === 0o700);
  const displayFile = join(runtime, "x-display");
  const marker = lstatSync(displayFile);
  assert.ok(marker.isFile() && marker.uid === uid);
  const display = readFileSync(displayFile, "utf8");
  assert.match(display, /^(0|[1-9][0-9]{0,9})\n$/);
  const number = display.trim();
  assert.equal(process.env.DISPLAY, `:${number}`);
  for (const path of [join(runtime, "outer"), `/tmp/.X11-unix/X${number}`]) {
    const socket = lstatSync(path);
    assert.ok(socket.isSocket() && socket.uid === uid, `Expected a private socket at ${path}`);
  }
}

requireIsolatedDisplay();

const run = promisify(execFile);
const editorBinary = realpathSync(PROGRAM);
const fixture = fileURLToPath(new URL("../../../../tests/fixtures/import/guitar.musicxml", import.meta.url));
const closeSource = fileURLToPath(new URL("./request-close.c", import.meta.url));
const root = await mkdtemp(join("/tmp", "too-loud-native-song-"));
const data = join(root, "data");
const tools = join(root, "tools");
const closeHelper = join(tools, "request-close");
const previousDataHome = process.env.XDG_DATA_HOME;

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
        if (answer?.kind === "opened" && answer.id === null) window.songCheck.closed = answer;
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

function singleNote(page) {
  const cells = page.score.parts[0].staves[0].bars[0].voices[0].cells;
  const events = cells.filter(({ kind }) => kind === "notes");
  assert.equal(events.length, 1);
  assert.equal(events[0].notes.length, 1);
  return events[0].notes[0];
}

async function notePage(app) {
  const page = await app.page(() => window.songCheck.page);
  return { page, note: singleNote(page) };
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

function ownedEditorPid(driverPid) {
  const editors = [];
  for (const id of readdirSync("/proc").filter((entry) => /^[1-9][0-9]*$/.test(entry))) {
    try {
      if (readlinkSync(`/proc/${id}/exe`) !== editorBinary) continue;
      const status = readFileSync(`/proc/${id}/status`, "utf8");
      if (Number(status.match(/^PPid:\s+([0-9]+)$/m)?.[1]) === driverPid) editors.push(id);
    } catch (error) {
      if (!["ENOENT", "ESRCH", "EACCES"].includes(error.code)) throw error;
    }
  }
  assert.equal(editors.length, 1, `Expected one editor process under WebDriver ${driverPid}`);
  return editors[0];
}

async function exited(pid, name) {
  for (let tries = 0; existsSync(`/proc/${pid}`); tries += 1) {
    assert.ok(tries < 100, `${name} (${pid}) remained after close`);
    await wait(50);
  }
}

async function withEditor(check) {
  const app = await openApp({ binary: editorBinary });
  let editorPid;
  try {
    editorPid = ownedEditorPid(app.driverPid);
    await observe(app);
    const requestClose = () => run(closeHelper, [String(app.driverPid), editorPid, editorBinary], { timeout: 2000 });
    return await check(app, requestClose, () => exited(editorPid, "The isolated editor"));
  } finally {
    try {
      await app.end();
    } finally {
      await exited(app.driverPid, "The isolated WebDriver");
      if (editorPid) await exited(editorPid, "The isolated editor");
    }
  }
}

async function openSaved(app) {
  await clickButton(app, "Project library,");
  await app.until(() =>
    [...document.querySelectorAll(".project-panel button")].some((button) => button.textContent === "Open Project 1"),
  );
  await clickButton(app, "Open Project 1");
  await app.until(() => window.songCheck.page?.project?.id === "1");
  const reopened = await notePage(app);
  assert.deepEqual(reopened.page.project, { id: "1", dirty: false });
  assert.equal(reopened.note.midi, 66);
  assert.deepEqual(reopened.note.stop, { string: 1, fret: 2 });
  assert.deepEqual([reopened.page.canUndo, reopened.page.canRedo], [false, false]);
  await preview(app, reopened.page.score, 66);
  assert.equal((await look(app)).focus, "sheet");
  return reopened;
}

const closePrompt = (app) =>
  app.until(() => document.querySelector(".project-dialog[open]")?.textContent.includes("Close project?"));

let passed = false;
try {
  await mkdir(data);
  await mkdir(tools);
  process.env.XDG_DATA_HOME = data;
  await run("cc", ["-Wall", "-Wextra", "-Werror", closeSource, "-o", closeHelper, "-lX11"], {
    env: { ...process.env, TMPDIR: tools },
    timeout: 10000,
  });
  const source = await withEditor(async (app, requestClose, waitForExit) => {
    await app.selectFile("input[aria-label='Score file']", fixture);
    await app.until(() => document.querySelector(".import-review")?.textContent.includes("Open imported score"));
    await clickButton(app, "Open imported score");
    await app.until(() => document.querySelector("#caret-text")?.textContent.includes("string 1 fret 0"));
    const source = await notePage(app);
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
    await requestClose();
    await waitForExit();
    console.log("ok  native import, linked edit, MIDI 64 to 66, keyboard Save and clean window close");
    return source;
  });

  const previousSession = await withEditor(async (app, requestClose, waitForExit) => {
    const reopened = await openSaved(app);
    assert.notEqual(reopened.page.score.session, source.page.score.session);
    assert.notEqual(reopened.note.note, source.note.note);

    await app.type("4");
    const dirty = await notePage(app);
    assert.equal(dirty.page.score.session, reopened.page.score.session);
    assert.deepEqual(dirty.page.project, { id: "1", dirty: true });
    assert.equal(dirty.note.midi, 68);
    assert.deepEqual(dirty.note.stop, { string: 1, fret: 4 });
    assert.deepEqual([dirty.page.canUndo, dirty.page.canRedo], [true, false]);

    await requestClose();
    await closePrompt(app);
    await clickButton(app, "Cancel");
    await app.until(() => !document.querySelector(".project-dialog[open]"));
    const kept = await app.page(
      (session) =>
        window.__TAURI_INTERNALS__.invoke("read", {
          call: {
            session,
            page: { first: 1, count: 1, step: { base: "quarter", dots: 0, tuplet: null }, voice: 1 },
          },
        }),
      dirty.page.score.session,
    );
    assert.equal(kept.score.session, dirty.page.score.session);
    assert.equal(kept.score.revision, dirty.page.score.revision);
    assert.deepEqual(kept.project, dirty.page.project);
    assert.deepEqual(singleNote(kept), dirty.note);
    assert.deepEqual([kept.canUndo, kept.canRedo], [true, false]);

    await requestClose();
    await closePrompt(app);
    await clickButton(app, "Discard and Close");
    await app.until(() => document.querySelector(".song-feedback")?.textContent.includes("Project closed"));
    const closed = await app.page(() => window.songCheck.closed);
    assert.equal(closed.id, null);
    assert.equal(closed.page.project, undefined);
    assert.notEqual(closed.page.score.session, dirty.page.score.session);
    assert.equal((await look(app)).focus, "sheet");
    await requestClose();
    await waitForExit();
    console.log("ok  native dirty window close prompted twice, kept the edit on Cancel, and closed after Discard");
    return dirty.page.score.session;
  });

  await withEditor(async (app, requestClose, waitForExit) => {
    const reopened = await openSaved(app);
    assert.notEqual(reopened.page.score.session, previousSession);
    await requestClose();
    await waitForExit();
    console.log("ok  fresh native process reopened saved MIDI 66 with empty history after Discard");
  });
  passed = true;
} finally {
  if (previousDataHome === undefined) delete process.env.XDG_DATA_HOME;
  else process.env.XDG_DATA_HOME = previousDataHome;
  if (passed) {
    await rm(root, { recursive: true, force: true });
  } else {
    await rm(tools, { recursive: true, force: true });
    console.error(`Kept synthetic Song project data at ${data}`);
  }
}
