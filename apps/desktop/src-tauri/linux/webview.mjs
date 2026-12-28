// Types real keys into the native window and reads its page.
//
//   cd apps/desktop
//   npm run tauri build
//   src-tauri/linux/headless.sh node src-tauri/linux/webview.mjs 0 2 Enter Alt+Down Ctrl+Z
//
// prints what the page says after each key. A script of its own can import
// `openApp`. Without webkit2gtk-4.1 put `src-tauri/linux/local-webkit.sh run`
// before each command.
//
// The keys come from the compositor, so they reach whichever window has the
// focus. WebKitWebDriver only starts the application, reads the page and
// clicks. On Arch Linux it is part of the package webkitgtk-6.0.
import { execFile, spawn } from "node:child_process";
import { readdir, readFile, readlink, writeFile } from "node:fs/promises";
import { setTimeout as wait } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const run = promisify(execFile);
/** What `npm run tauri build` makes. */
const RELEASE = fileURLToPath(new URL("../target/release/too-loud", import.meta.url));
/** The program under test. */
export const PROGRAM = process.env.TOO_LOUD_BINARY ?? RELEASE;
const PORT = 4444;
const STARTUP_MS = 15_000;
const COMMAND_MS = 15_000;
const DELETE_MS = 2_000;
const REAP_MS = 1_000;
const system = { spawn, fetch, readdir, readFile, readlink, setTimeout, clearTimeout };

const KEYSYMS = { Enter: "Return", Backspace: "BackSpace", Space: "space", "-": "minus", "=": "equal", ".": "period" };
const DRIVER_KEYS = {
  Backspace: "\uE003",
  Enter: "\uE007",
  Shift: "\uE008",
  Ctrl: "\uE009",
  Alt: "\uE00A",
  Escape: "\uE00C",
  Space: "\uE00D",
  End: "\uE010",
  Home: "\uE011",
  Left: "\uE012",
  Up: "\uE013",
  Right: "\uE014",
  Down: "\uE015",
  Delete: "\uE017",
};
const ELEMENT_ID = "element-6066-11e4-a52e-4f735466cecf";

/** Converts a shortcut into balanced WebDriver Actions. */
function driverKeys(key) {
  const keys = key.split("+").map((part) => DRIVER_KEYS[part] ?? part.toLowerCase());
  return [
    ...keys.map((value) => ({ type: "keyDown", value })),
    ...keys.reverse().map((value) => ({ type: "keyUp", value })),
  ];
}

/** Presses a key such as `7`, `Enter`, `Shift+=` or `Ctrl+Z`, wherever the focus is. */
export async function press(key) {
  const names = key.split("+");
  const name = names.pop();
  const shortcut = `{ mods = "${names.join(" ").toUpperCase()}", key = "${KEYSYMS[name] ?? name}" }`;
  const { stdout } = await run("hyprctl", ["dispatch", `hl.dsp.send_shortcut(${shortcut})`]);
  if (stdout.trim() !== "ok") throw new Error(`${key} could not be pressed: ${stdout}`);
}

class WebDriverError extends Error {
  constructor(value) {
    super(`${value.error}: ${value.message}`);
    this.code = value.error;
  }
}

/** Prove that the new child owns the listener before sending it any commands. */
async function ownsListener(pid, io) {
  const proc = `/proc/${pid}`;
  const port = PORT.toString(16).toUpperCase().padStart(4, "0");
  const readIfPresent = (read) =>
    read.catch((error) => {
      if (error.code !== "ENOENT" && error.code !== "ESRCH") throw error;
      return null;
    });
  const sockets = new Set();
  for (const table of ["tcp", "tcp6"]) {
    const text = await readIfPresent(io.readFile(`${proc}/net/${table}`, "utf8"));
    for (const line of (text ?? "").split("\n").slice(1)) {
      const fields = line.trim().split(/\s+/);
      const [address, localPort] = fields[1]?.split(":") ?? [];
      const addresses =
        table === "tcp"
          ? ["0100007F", "00000000"]
          : ["0000000000000000FFFF00000100007F", "00000000000000000000000000000000"];
      if (localPort === port && fields[3] === "0A" && addresses.includes(address)) sockets.add(`socket:[${fields[9]}]`);
    }
  }
  if (sockets.size === 0) return false;
  const handles = await readIfPresent(io.readdir(`${proc}/fd`));
  for (const handle of handles ?? []) {
    sockets.delete(await readIfPresent(io.readlink(`${proc}/fd/${handle}`)));
  }
  return sockets.size === 0;
}

/** Starts the application and waits until the caret stands in the score. Always `end` it. */
export async function openApp({ binary = PROGRAM, args = [] } = {}, io = system) {
  const env = { ...process.env, TAURI_WEBVIEW_AUTOMATION: "true" };
  const driver = io.spawn("WebKitWebDriver", [`--port=${PORT}`], { env, stdio: ["ignore", "ignore", "inherit"] });
  const lost = new AbortController();
  const { promise: reaped, resolve: reportClose } = Promise.withResolvers();
  let exited = false;
  let cleanup;
  let exitError;
  const onError = (error) => {
    if (cleanup && driver.pid !== undefined) exitError ??= error;
    lost.abort(error);
  };
  const onExit = (code, signal) => {
    exited = true;
    lost.abort(new Error(`WebKitWebDriver exited (${signal ?? code})`));
  };
  const onClose = () => {
    exited = true;
    lost.abort(new Error("WebKitWebDriver closed"));
    reportClose();
  };
  driver.on("error", onError);
  driver.once("exit", onExit);
  driver.once("close", onClose);

  async function bounded(ms, description, parent, work) {
    const deadline = new AbortController();
    const signal = parent ? AbortSignal.any([parent, deadline.signal]) : deadline.signal;
    signal.throwIfAborted();
    const { promise: interrupted, reject } = Promise.withResolvers();
    const abort = () => reject(signal.reason);
    signal.addEventListener("abort", abort, { once: true });
    const timer = io.setTimeout(() => deadline.abort(new DOMException(`${description} timed out`, "TimeoutError")), ms);
    try {
      return await Promise.race([Promise.resolve().then(() => work(signal)), interrupted]);
    } finally {
      io.clearTimeout(timer);
      signal.removeEventListener("abort", abort);
    }
  }

  const call = (method, path, body, parent, ms = COMMAND_MS) =>
    bounded(ms, `${method} ${path}`, parent ? AbortSignal.any([lost.signal, parent]) : lost.signal, async (signal) => {
      signal.throwIfAborted();
      const headers = { "content-type": "application/json" };
      const answer = await io.fetch(`http://127.0.0.1:${PORT}${path}`, {
        method,
        headers,
        body: body && JSON.stringify(body),
        signal,
      });
      const { value } = await answer.json();
      if (!answer.ok) throw new WebDriverError(value);
      return value;
    });

  let session;
  async function end() {
    const failures = [];
    if (session) {
      try {
        await call("DELETE", session, undefined, undefined, DELETE_MS);
      } catch (error) {
        if (!(error instanceof WebDriverError && error.code === "invalid session id")) failures.push(error);
      }
    }
    try {
      for (const signal of ["SIGTERM", "SIGKILL"]) {
        try {
          if (!exited && driver.pid !== undefined) driver.kill(signal);
          await bounded(REAP_MS, "Waiting for WebKitWebDriver to exit", undefined, () => reaped);
          break;
        } catch (error) {
          failures.push(error);
        }
      }
      if (exitError) failures.push(exitError);
    } finally {
      driver.off("error", onError);
      driver.off("exit", onExit);
      driver.off("close", onClose);
    }
    if (failures.length === 1) throw failures[0];
    if (failures.length > 1) throw new AggregateError(failures, "Could not clean up WebKitWebDriver");
  }

  const page = (work, values, signal) =>
    call("POST", `${session}/execute/sync`, { script: `return (${work})(...arguments)`, args: values }, signal);
  async function until(work, values, signal) {
    for (let tries = 0; !(await page(work, values, signal)); tries += 1) {
      if (tries === 200) throw new Error(`The page never fulfilled ${work}`);
      await wait(50, undefined, { signal });
    }
  }
  const settled = (signal) =>
    page(
      () =>
        new Promise((resolve, reject) => {
          const finish = (error) => {
            clearTimeout(timer);
            clearTimeout(limit);
            watch.disconnect();
            if (error) reject(error);
            else resolve();
          };
          let timer = setTimeout(finish, 120);
          const limit = setTimeout(() => finish(new Error("The page did not settle")), 10_000);
          const watch = new MutationObserver(() => {
            clearTimeout(timer);
            timer = setTimeout(finish, 120);
          });
          watch.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
        }),
      [],
      signal,
    );

  const app = {
    driverPid: driver.pid,
    /** Runs a function in the page. Its arguments and its result travel as JSON. */
    page: (work, ...values) => page(work, values),
    /** Waits until a function in the page returns something. */
    until: (work, ...values) => until(work, values),
    /** Waits until nothing in the page has changed for a moment. */
    settled: () => settled(),
    /** Uses WebDriver in the software-only compositor, otherwise the compositor's keyboard. */
    type: async (...keys) => {
      if (process.env.TOO_LOUD_WEBVIEW_KEYS === "webdriver" && keys.length > 0) {
        await call("POST", `${session}/actions`, {
          actions: [{ type: "key", id: "keyboard", actions: keys.flatMap(driverKeys) }],
        });
      } else {
        for (const key of keys) await press(key);
      }
      await app.settled();
    },
    /** Selects a real fixture-backed File using WebDriver, bypassing the platform chooser dialog. */
    selectFile: async (selector, path) => {
      const element = await call("POST", `${session}/element`, { using: "css selector", value: selector });
      await call("POST", `${session}/element/${element[ELEMENT_ID]}/value`, { text: path });
    },
    /** Saves the WebView's own screenshot without needing compositor capture. */
    screenshot: async (path) => {
      const png = await call("GET", `${session}/screenshot`);
      await writeFile(path, Buffer.from(png, "base64"));
    },
    /** Opens one of the scores by the value that it has in the list. */
    openScore: async (value) => {
      await app.page((value) => {
        const list = document.querySelector('select[aria-label="Open a score"]');
        if (!(list instanceof HTMLSelectElement)) throw new Error("Missing the score chooser.");
        list.value = value;
        list.dispatchEvent(new Event("change", { bubbles: true }));
      }, value);
      await app.settled();
    },
    /** Clicks at a place in the page, in CSS pixels. Button 2 is the right one. */
    click: async (x, y, button = 0) => {
      const actions = [
        { type: "pointerMove", x: Math.round(x), y: Math.round(y) },
        { type: "pointerDown", button },
        { type: "pointerUp", button },
      ];
      await call("POST", `${session}/actions`, { actions: [{ type: "pointer", id: "mouse", actions }] });
      await app.settled();
    },
    /** Photographs the whole desktop as the compositor shows it. */
    photograph: (path) => run("grim", [path]),
    /** Closes the editor window while the WebDriver session still exists. */
    closeWindow: (signal) => call("DELETE", `${session}/window`, undefined, signal),
    end: () => (cleanup ??= Promise.resolve().then(end)),
  };
  try {
    await bounded(STARTUP_MS, "Starting WebKitWebDriver and opening the editor", lost.signal, async (signal) => {
      while (true) {
        signal.throwIfAborted();
        if (driver.pid !== undefined && (await ownsListener(driver.pid, io))) {
          if ((await call("GET", "/status", undefined, signal)).ready === true) break;
        }
        await wait(100, undefined, { signal });
      }
      if (!(await ownsListener(driver.pid, io))) throw new Error("WebKitWebDriver lost its listener before opening");
      const capabilities = { alwaysMatch: { "webkitgtk:browserOptions": { binary, args } } };
      const started = await call("POST", "/session", { capabilities }, signal);
      if (typeof started?.sessionId !== "string" || !started.sessionId) {
        throw new Error("WebKitWebDriver did not return a session id");
      }
      session = `/session/${encodeURIComponent(started.sessionId)}`;
      await until(() => document.querySelector("#caret-text")?.textContent, [], signal);
      await settled(signal);
    });
    return app;
  } catch (error) {
    try {
      await app.end();
    } catch (cleanupError) {
      if (cleanupError !== error) {
        throw new AggregateError([error, cleanupError], error.message, { cause: error });
      }
    }
    throw error;
  }
}

/** What a musician can see and hear of the caret, in the words of the page. */
export const look = (app) =>
  app.page(() => ({
    caret: document.querySelector("#caret-text")?.textContent,
    marks: document.querySelectorAll(".selection").length,
    message: document.querySelector("[role=alert], [role=dialog]")?.textContent,
    focus: document.hasFocus() && document.activeElement?.className,
  }));

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const app = await openApp();
  try {
    console.log("start".padEnd(10), JSON.stringify(await look(app)));
    for (const key of process.argv.slice(2)) {
      await app.type(key);
      console.log(key.padEnd(10), JSON.stringify(await look(app)));
    }
    if (process.env.PICTURE) await app.photograph(process.env.PICTURE);
  } finally {
    await app.end();
  }
}
