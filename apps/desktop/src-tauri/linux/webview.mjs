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
import { writeFile } from "node:fs/promises";
import { setTimeout as wait } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const run = promisify(execFile);
/** What `npm run tauri build` makes. */
const RELEASE = fileURLToPath(new URL("../target/release/too-loud", import.meta.url));
/** The program under test. */
export const PROGRAM = process.env.TOO_LOUD_BINARY ?? RELEASE;
const PORT = 4444;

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

/** Starts the application and waits until the caret stands in the score. Always `end` it. */
export async function openApp({ binary = PROGRAM, args = [] } = {}) {
  const env = { ...process.env, TAURI_WEBVIEW_AUTOMATION: "true" };
  const driver = spawn("WebKitWebDriver", [`--port=${PORT}`], { env, stdio: ["ignore", "ignore", "inherit"] });
  const call = async (method, path, body, signal) => {
    const headers = { "content-type": "application/json" };
    const answer = await fetch(`http://127.0.0.1:${PORT}${path}`, {
      method,
      headers,
      body: body && JSON.stringify(body),
      signal,
    });
    const { value } = await answer.json();
    if (!answer.ok) throw new Error(`${value.error}: ${value.message}`);
    return value;
  };
  for (let tries = 0; !(await call("GET", "/status").catch(() => null)); tries += 1) {
    if (tries === 50) throw new Error("WebKitWebDriver did not start");
    await wait(100);
  }
  const capabilities = { alwaysMatch: { "webkitgtk:browserOptions": { binary, args } } };
  const { sessionId } = await call("POST", "/session", { capabilities });
  const session = `/session/${sessionId}`;

  const app = {
    driverPid: driver.pid,
    /** Runs a function in the page. Its arguments and its result travel as JSON. */
    page: (work, ...values) =>
      call("POST", `${session}/execute/sync`, { script: `return (${work})(...arguments)`, args: values }),
    /** Waits until a function in the page returns something. */
    until: async (work, ...values) => {
      for (let tries = 0; !(await app.page(work, ...values)); tries += 1) {
        if (tries === 200) throw new Error(`The page never fulfilled ${work}`);
        await wait(50);
      }
    },
    /** Waits until nothing in the page has changed for a moment. */
    settled: () =>
      app.page(
        () =>
          new Promise((resolve) => {
            let timer = setTimeout(resolve, 120);
            const watch = new MutationObserver(() => {
              clearTimeout(timer);
              timer = setTimeout(resolve, 120);
            });
            watch.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
          }),
      ),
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
        const list = document.querySelector("select");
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
    end: async () => {
      await call("DELETE", session).catch(() => {});
      driver.kill();
    },
  };
  await app.until(() => document.querySelector("#caret-text")?.textContent);
  await app.settled();
  return app;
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
