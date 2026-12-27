// Run through headless.sh --software against a fresh unbundled release.
import assert from "node:assert/strict";
import { lstatSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./webview.mjs";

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
  assert.match(display, /^(0|[1-9][0-9]{0,9})\n$/u);
  const number = display.trim();
  assert.equal(process.env.DISPLAY, `:${number}`);
  for (const path of [join(runtime, "outer"), `/tmp/.X11-unix/X${number}`]) {
    const socket = lstatSync(path);
    assert.ok(socket.isSocket() && socket.uid === uid, `Expected a private socket at ${path}`);
  }
  const data = process.env.XDG_DATA_HOME;
  assert.ok(data);
  const home = lstatSync(data);
  assert.ok(home.isDirectory() && home.uid === uid && (home.mode & 0o777) === 0o700);
  for (const path of [process.env.XDG_CACHE_HOME, process.env.XDG_CONFIG_HOME, process.env.XDG_STATE_HOME]) {
    assert.equal(path, data);
  }
  process.env.HOME = data;
}

requireIsolatedDisplay();

const OPENER = ".inspector button.edit-capo";
const INPUT = "dialog.capo-dialog[open] .capo-settings input";
const KEEP = "dialog.capo-dialog[open] button[title^='Keep the current frets']";
// WebDriver's Tab key code. The harness accepts already encoded special keys.
const TAB = "\uE004";

async function click(app, selector) {
  await app.until((selector) => {
    const button = document.querySelector(selector);
    return button && !button.disabled && button.getAttribute("aria-disabled") !== "true";
  }, selector);
  const point = await app.page((selector) => {
    const { x, y, width, height } = document.querySelector(selector).getBoundingClientRect();
    return [x + width / 2, y + height / 2];
  }, selector);
  await app.click(...point);
}

async function tabTo(app, selector) {
  for (let count = 0; count < 60; count++) {
    if (await app.page((selector) => document.activeElement?.matches(selector), selector)) return;
    await app.type(TAB);
  }
  assert.fail(`Tab could not reach ${selector}`);
}

function score(app) {
  return app.page(() => {
    const capo = [...document.querySelectorAll(".inspector-facts dt")].find((label) => label.textContent === "Capo");
    return {
      capo: capo?.nextElementSibling?.textContent,
      caret: document.querySelector("#caret-text")?.textContent,
      focus: document.activeElement?.className,
    };
  });
}

async function apply(app, keyboard) {
  await app.until((selector) => document.activeElement?.matches(selector), INPUT);
  await app.type("Ctrl+a", "2");
  if (keyboard) {
    await tabTo(app, KEEP);
    await app.type("Enter");
  } else {
    await click(app, KEEP);
  }
  await app.until(
    () =>
      !document.querySelector("dialog.capo-dialog") &&
      /sounds F♯4/u.test(document.querySelector("#caret-text")?.textContent ?? ""),
  );
  const changed = await score(app);
  assert.equal(changed.capo, "2");
  assert.match(changed.caret, /string 1 fret 0/u);
  return changed;
}

const app = await openApp();
try {
  await app.type("0");
  await app.until(() => /sounds E4, string 1 fret 0/u.test(document.querySelector("#caret-text")?.textContent ?? ""));
  await click(app, OPENER);
  await app.until((selector) => document.activeElement?.matches(selector), INPUT);
  await app.type("Escape");
  const cancellation = await app.page((selector) => document.activeElement?.matches(selector), OPENER);

  await click(app, OPENER);
  const applied = await apply(app, false);
  await app.type("Ctrl+z");
  if (applied.focus === "sheet") {
    await app.until(() => /sounds E4, string 1 fret 0/u.test(document.querySelector("#caret-text")?.textContent ?? ""));
  }
  const undone = await score(app);
  const undo = undone.capo === "None" && /sounds E4, string 1 fret 0/u.test(undone.caret);
  assert.deepEqual({ cancellation, focus: applied.focus, undo }, { cancellation: true, focus: "sheet", undo: true });

  await tabTo(app, OPENER);
  await app.type("Enter");
  const keyboard = await apply(app, true);
  assert.equal(keyboard.focus, "sheet");
  console.log("PASS native capo Escape, pointer and keyboard Apply, and immediate single Undo");
} finally {
  await app.end();
}
