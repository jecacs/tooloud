// Checks that the editor goes on after another native window had the keyboard.
//
//   cd apps/desktop
//   npm run tauri build
//   (cd src-tauri && cargo build --release --features tauri/custom-protocol --example plugin_window_stand_in)
//   src-tauri/linux/headless.sh node src-tauri/linux/focus-check.mjs
//
// It needs wtype for a real Alt+Tab.
//
// The second window is only a stand-in. A plug-in draws its own window and
// takes keys by its own code, so this check proves nothing about one.
import assert from "node:assert/strict";
import { execFile, execFileSync } from "node:child_process";
import { open } from "node:fs/promises";
import { setTimeout as wait } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { look, openApp, press } from "./webview.mjs";

const run = promisify(execFile);
const EDITOR = "Too Loud";
const STAND_IN = "Stand-in for a plug-in window";
const binary = fileURLToPath(new URL("../target/release/examples/plugin_window_stand_in", import.meta.url));

const activeWindow = async () => JSON.parse((await run("hyprctl", ["activewindow", "-j"])).stdout).title;
async function hasTheKeyboard(title) {
  for (let tries = 0; tries < 60 && (await activeWindow()) !== title; tries += 1) await wait(50);
  assert.equal(await activeWindow(), title);
}
/** A real Alt+Tab. The compositor takes it and moves the focus itself. */
const altTab = () => run("wtype", ["-M", "alt", "-k", "Tab", "-m", "alt"]);
const closeActiveWindow = () => run("hyprctl", ["dispatch", "hl.dsp.window.close()"]);

const orders = `${process.env.XDG_RUNTIME_DIR}/orders`;
execFileSync("mkfifo", [orders]);
const pipe = await open(orders, "r+");
const app = await openApp({ binary, args: [orders] });

/** Compares the beat of the caret and the fret that stands there. */
async function step(what, beat, fret, focus = "sheet") {
  await app.settled();
  const now = await look(app);
  console.log(what.padEnd(52), now.focus ? "focus in the score |" : "focus elsewhere    |", now.caret);
  const found = /beat (\d+), string 1:.*?(?:fret (\d+)|empty)/i.exec(now.caret);
  assert.deepEqual(
    [found?.[1], found?.[2] ?? "empty", now.focus],
    [beat, fret, focus].map((part) => part && String(part)),
  );
}

try {
  await app.type("5", "Enter", "Right");
  await step("fret 5 is entered, the caret is on beat 2", 2, "empty");

  await pipe.write("open\n");
  await hasTheKeyboard(STAND_IN);
  await step("the stand-in opened and has the keyboard", 2, "empty", false);
  for (const key of ["7", "Enter", "Delete", "Left", "Ctrl+Z"]) await press(key);
  await step("7 Enter Delete Left Ctrl+Z went to the stand-in", 2, "empty", false);
  await app.photograph(process.env.PICTURE ?? "/dev/null");
  await closeActiveWindow();
  await hasTheKeyboard(EDITOR);
  await step("the stand-in is closed", 2, "empty");
  await app.type("7", "Enter");
  await step("7 Enter without a click", 2, 7);
  await app.type("Left");
  await step("Left: the first note is untouched", 1, 5);
  await app.type("Right", "Right");

  await pipe.write("open\n");
  await hasTheKeyboard(STAND_IN);
  await altTab();
  await hasTheKeyboard(EDITOR);
  await app.type("8", "Enter");
  await step("Alt+Tab to the editor, 8 Enter without a click", 3, 8);
  await altTab();
  await hasTheKeyboard(STAND_IN);
  for (const key of ["3", "Enter", "Ctrl+Z"]) await press(key);
  await step("Alt+Tab to the stand-in, 3 Enter Ctrl+Z went there", 3, 8, false);
  await altTab();
  await hasTheKeyboard(EDITOR);
  await app.type("Right", "9");
  await step("Alt+Tab back, Right, 9 without a click", 4, 9);
  await app.type("Ctrl+Z");
  await step("Ctrl+Z takes back only the 9", 4, "empty");
  console.log("passed, for a stand-in window only");
} finally {
  await app.end();
  await pipe.close();
}
