// Checks what the native window may do, and that it starts and ends cleanly.
//
//   cd apps/desktop
//   npm run tauri build
//   src-tauri/linux/headless.sh node src-tauri/linux/shell-check.mjs
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { setTimeout as wait } from "node:timers/promises";
import { look, openApp, PROGRAM } from "./webview.mjs";

const passed = (what) => console.log(`ok  ${what}`);
const hyprctl = (...args) => execFileSync("hyprctl", args, { encoding: "utf8" });

const app = await openApp();
try {
  const answers = await app.page(async () => {
    const { invoke } = window.__TAURI_INTERNALS__;
    const commands = {
      "plugin:window|close": { label: "main" },
      "plugin:webview|create_webview_window": { options: { label: "second", url: "index.html" } },
      "plugin:event|emit": { event: "any" },
      "plugin:path|resolve_directory": { directory: 1 },
      "plugin:resources|close": { rid: 0 },
      anything: {},
    };
    const answers = {};
    for (const [command, args] of Object.entries(commands)) {
      answers[command] = await invoke(command, args).then(() => "allowed", String);
    }
    return answers;
  });
  for (const [command, answer] of Object.entries(answers)) {
    assert.match(answer, /not allowed/);
    passed(`refused: ${command}`);
  }

  // The driver shows no menu, but the page gets the same event as from a user.
  await app.page(() => {
    window.addEventListener("contextmenu", (event) => setTimeout(() => (window.menuRefused = event.defaultPrevented)));
  });
  await app.click(700, 600, 2);
  assert.equal(await app.page(() => window.menuRefused), true);
  passed("a right click does not offer to reload the page");

  const error = await app.page(() =>
    window.__TAURI_INTERNALS__
      .invoke("read", {
        call: {
          session: "none",
          page: {
            first: 1,
            count: 8,
            step: { base: "quarter", dots: 0, tuplet: null },
            staff: null,
            voice: 1,
            caret: null,
          },
        },
      })
      .then(
        () => null,
        (error) => error,
      ),
  );
  assert.equal(error.reason, "closedSession");
  passed("a wrong call of an allowed command answers with a reason");

  const blocked = await app.page(async () => {
    const blocked = [];
    document.addEventListener("securitypolicyviolation", (event) => blocked.push(event.effectiveDirective));
    const style = document.createElement("style");
    style.textContent = "body { display: none }";
    document.head.append(style);
    const script = document.createElement("script");
    script.textContent = "window.injected = true";
    document.head.append(script);
    const image = new Image();
    image.src = "https://example.com/image.png";
    await fetch("https://example.com/").catch(() => {});
    await new Promise((resolve) => setTimeout(resolve, 200));
    return [...blocked, window.injected ?? "no script ran"].sort();
  });
  assert.deepEqual(blocked, ["connect-src", "img-src", "no script ran", "script-src-elem", "style-src-elem"]);
  passed("blocked: style and script elements, remote images and requests");

  await app.type("7", "Enter");
  for (const address of [
    "https://example.com/",
    "http://127.0.0.1:9/",
    "file:///etc/hostname",
    "data:text/html,gone",
    "tauri://localhost/licenses.md",
  ]) {
    await app.page((address) => {
      location.href = address;
    }, address);
    await wait(300);
    assert.match((await look(app)).caret, /string 1 fret 7/);
    passed(`the page stays: ${address}`);
  }
} finally {
  await app.end();
}

const windowIsOpen = () => JSON.parse(hyprctl("clients", "-j")).some(({ title }) => title === "Too Loud");
const helpers = () => execFileSync("ps", ["-eo", "comm"], { encoding: "utf8" }).match(/^WebKit(Web|Net)/gm) ?? [];
async function until(true_, what) {
  for (let tries = 0; !true_(); tries += 1) {
    assert.ok(tries < 100, what);
    await wait(50);
  }
}

await until(() => helpers().length === 0, "helper processes stayed after the first run");
for (const round of ["start and close", "start again and close"]) {
  const child = spawn(PROGRAM, { stdio: "ignore" });
  const ended = new Promise((resolve) => child.on("exit", (status, signal) => resolve({ status, signal })));
  await until(windowIsOpen, "the window never opened");
  await until(() => helpers().length === 2, "the page never started");
  hyprctl("dispatch", 'hl.dsp.window.close({ window = "title:^Too Loud$" })');
  assert.deepEqual(await ended, { status: 0, signal: null });
  await until(() => helpers().length === 0, "helper processes stayed");
  passed(`${round}: status 0 and no process left`);
}
