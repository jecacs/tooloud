// Closes the native window while test-only meter animation and a deferred
// drawing callback are pending in its WebView. Run with the isolated compositor.
//
//   cd apps/desktop
//   npm run tauri build -- --no-bundle
//   src-tauri/linux/headless.sh node src-tauri/linux/lifecycle-check.mjs
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { setTimeout as wait } from "node:timers/promises";
import { moveMeters } from "../../test/probe.ts";
import { look, openApp } from "./webview.mjs";

assert.ok(existsSync(`${process.env.XDG_RUNTIME_DIR}/outer`), "Run this check through linux/headless.sh");

const hyprctl = (...args) => execFileSync("hyprctl", args, { encoding: "utf8" }).trim();
const editorPid = () => JSON.parse(hyprctl("clients", "-j")).find(({ title }) => title === "Too Loud")?.pid;
const processes = () => execFileSync("ps", ["-eo", "pid=,comm="], { encoding: "utf8" });
// Linux truncates the executable name in `comm` to 15 characters.
const webKitHelpers = () => processes().match(/^[ \t]*\d+[ \t]+WebKit(?:WebProc|Network|GPU)\S*$/gm) ?? [];

async function until(condition, message) {
  for (let tries = 0; !condition(); tries += 1) {
    assert.ok(tries < 100, message);
    await wait(50);
  }
}

async function closeWindow(app) {
  const pid = editorPid();
  assert.ok(pid, "the compositor never saw the native window");
  await until(() => webKitHelpers().length > 0, "no WebKit helper was observed while the score was open");
  assert.equal(hyprctl("dispatch", 'hl.dsp.window.close({ window = "title:^Too Loud$" })'), "ok");
  // Both exercises edit an unsaved score. Confirm the close without waiting on a disappearing page.
  await app.until(() => document.querySelector("dialog[open]"));
  const confirmed = await app.page(() => {
    const discard = [...document.querySelectorAll("dialog[open] button")].find(
      (button) => button.textContent.trim() === "Discard and Close",
    );
    if (!discard || discard.disabled) return false;
    setTimeout(() => discard.click(), 0);
    return true;
  });
  assert.equal(confirmed, true);
  await until(() => !editorPid() && !existsSync(`/proc/${pid}`), `Too Loud (PID ${pid}) stayed after close`);
  await until(() => webKitHelpers().length === 0, "WebKit helpers stayed after close");
}

const drawing = (app) => app.page(() => document.querySelector(".drawing")?.innerHTML);
const blankCaret = "Bar 1, beat 1, string 1: empty";
assert.equal(editorPid(), undefined, "the isolated compositor already has an editor window");
assert.deepEqual(webKitHelpers(), [], "the isolated desktop already has WebKit helper processes");

let originalDrawing;
let due;
const first = await openApp();
try {
  await first.until(() => document.querySelector(".drawing svg") && Boolean(document.querySelector(".caret")));
  assert.equal((await look(first)).caret, blankCaret);
  originalDrawing = await drawing(first);
  await first.type("7");
  await first.until(
    () =>
      document.querySelector("#caret-text")?.textContent?.includes("fret 7") &&
      document.querySelectorAll(".selection").length === 2,
  );
  assert.ok((await drawing(first)) !== originalDrawing, "the first edit did not change the drawing");

  await first.page(moveMeters);
  await first.until(() => Number(document.querySelector("canvas[data-frames]")?.dataset.frames) > 2);
  due = await first.page(() => {
    const delay = 5000;
    setTimeout(() => {
      document.querySelector(".drawing").textContent = "Late simulated layout";
    }, delay);
    return Date.now() + delay;
  });
  await closeWindow(first);
  assert.ok(Date.now() < due, "the first WebView took longer to exit than the simulated callback delay");
  console.log("ok  closed the native editor with the simulated meter running and the drawing callback pending");
} finally {
  await first.end();
}
await until(() => !processes().includes("WebKitWebDriver"), "the first WebKitWebDriver stayed after cleanup");

const reopened = await openApp();
try {
  await reopened.until(() => document.querySelector(".drawing svg") && Boolean(document.querySelector(".caret")));
  await wait(Math.max(0, due - Date.now()));
  const { caret, focus, marks } = await look(reopened);
  assert.equal(caret, blankCaret);
  assert.equal(focus, "sheet");
  assert.equal(marks, 0);
  assert.ok(
    (await drawing(reopened)) === originalDrawing,
    "reopened score drawing differs from the original blank one",
  );
  assert.deepEqual(
    await reopened.page(() => ({
      meters: document.querySelectorAll("canvas[data-frames]").length,
      undo: document.querySelector('button[aria-label="Undo"]')?.disabled,
      redo: document.querySelector('button[aria-label="Redo"]')?.disabled,
    })),
    { meters: 0, undo: true, redo: true },
  );
  await reopened.type("0");
  await reopened.until(
    () =>
      document.querySelector("#caret-text")?.textContent?.includes("fret 0") &&
      document.querySelectorAll(".selection").length === 2,
  );
  await closeWindow(reopened);
  console.log(
    "ok  reopened to a blank score with fresh history and working keyboard entry; no WebKit helpers remained",
  );
} finally {
  await reopened.end();
}
