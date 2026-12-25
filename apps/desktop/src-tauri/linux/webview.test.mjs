import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { test } from "node:test";
import { openApp } from "./webview.mjs";

const response = (value, ok = true) => ({ ok, json: async () => ({ value }) });
const stalled = () => new Promise(() => {});
const turn = () => new Promise(setImmediate);
const LISTENER =
  "sl local_address rem_address st tx_queue:rx_queue tr:tm->when retrnsmt uid timeout inode\n" +
  " 0: 0100007F:115C 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 123\n";

function standIn({ reply = () => undefined, unowned = false, spawnError, ignoreTerm = false } = {}) {
  const driver = new EventEmitter();
  const kills = [];
  const requests = [];
  const timers = new Map();
  if (!spawnError) driver.pid = 42;
  driver.kill = (signal) => {
    kills.push(signal);
    if (ignoreTerm && signal === "SIGTERM") return true;
    queueMicrotask(() => {
      driver.emit("exit", null, signal);
      driver.emit("close", null, signal);
    });
    return true;
  };
  const io = {
    spawn() {
      if (spawnError) {
        queueMicrotask(() => {
          driver.emit("error", spawnError);
          driver.emit("close");
        });
      }
      return driver;
    },
    readFile: async (path) => (path === "/proc/42/net/tcp" ? LISTENER : ""),
    readdir: async () => ["3"],
    readlink: async () => (unowned ? "socket:[456]" : "socket:[123]"),
    async fetch(url, { method, signal }) {
      const path = new URL(url).pathname;
      requests.push({ method, path, signal });
      const value = reply(method, path, signal);
      if (value !== undefined) return value;
      if (path === "/status") return response({ ready: true });
      if (path === "/session") return response({ sessionId: "sample" });
      if (path.endsWith("/execute/sync")) return response("ready");
      return response(null);
    },
    setTimeout(callback, delay) {
      const timer = {};
      timers.set(timer, { callback, delay });
      return timer;
    },
    clearTimeout: (timer) => timers.delete(timer),
  };
  function expire(ms) {
    const matches = [...timers.values()].filter(({ delay }) => delay === ms);
    assert.equal(matches.length, 1, `expected one pending ${ms} ms timer`);
    matches[0].callback();
  }
  return { driver, kills, requests, timers, expire, open: () => openApp({}, io) };
}

function assertReleased(fake) {
  assert.equal(fake.timers.size, 0);
  assert.deepEqual(fake.driver.eventNames(), []);
}

test("failed session initialization reaps the driver before rejecting", async () => {
  const fake = standIn({
    reply: (method, path) =>
      method === "POST" && path === "/session"
        ? response({ error: "session not created", message: "fixture failure" }, false)
        : undefined,
  });
  await assert.rejects(fake.open(), /session not created: fixture failure/);
  assert.deepEqual(fake.kills, ["SIGTERM"]);
  assertReleased(fake);
});

test("an error while reading the initial caret deletes the session and preserves the cause", async () => {
  const cause = new Error("fixture failed to reach caret");
  const fake = standIn({
    reply: (method, path) => {
      if (path.endsWith("/execute/sync")) return Promise.reject(cause);
      if (method === "DELETE") return response({ error: "unknown error", message: "fixture cleanup error" }, false);
    },
  });
  await assert.rejects(fake.open(), (error) => {
    assert.equal(error.cause, cause);
    assert.equal(error.errors[0], cause);
    assert.match(error.errors[1].message, /fixture cleanup error/);
    return true;
  });
  assert.equal(fake.requests.filter(({ method }) => method === "DELETE").length, 1);
  assert.deepEqual(fake.kills, ["SIGTERM"]);
  assertReleased(fake);
});

test("a stalled startup response body expires and the driver is reaped", async () => {
  const fake = standIn({ reply: (_, path) => (path === "/status" ? { ok: true, json: stalled } : undefined) });
  const opened = assert.rejects(fake.open(), /Starting WebKitWebDriver.*timed out/);
  await turn();
  assert.equal(fake.requests[0].path, "/status");
  // The startup deadline was armed before the command deadline.
  const startup = fake.timers.values().next().value;
  assert.equal(startup.delay, 15_000);
  startup.callback();
  await opened;
  assert.equal(fake.requests[0].signal.aborted, true);
  assert.deepEqual(fake.kills, ["SIGTERM"]);
  assertReleased(fake);
});

test("startup times out and deletes its session if the initial caret never appears", async () => {
  const fake = standIn({ reply: (_, path) => (path.endsWith("/execute/sync") ? response(null) : undefined) });
  const opened = assert.rejects(fake.open(), /Starting WebKitWebDriver.*timed out/);
  await turn();
  assert.equal(fake.requests.at(-1).path, "/session/sample/execute/sync");
  fake.expire(15_000);
  await opened;
  assert.equal(fake.requests.at(-1).method, "DELETE");
  assert.equal(fake.requests.at(-1).path, "/session/sample");
  assert.deepEqual(fake.kills, ["SIGTERM"]);
  assertReleased(fake);
});

test("a stalled session DELETE still reaps the driver", async () => {
  const fake = standIn({ reply: (method) => (method === "DELETE" ? { ok: true, json: stalled } : undefined) });
  const app = await fake.open();
  const closed = app.end();
  const refused = assert.rejects(closed, /DELETE.*timed out/);
  // Allow the request and its response reader to start before firing the timeout.
  await turn();
  fake.expire(2_000);
  await refused;
  assert.deepEqual(fake.kills, ["SIGTERM"]);
  assertReleased(fake);
});

test("a listener from a different child never receives requests", async () => {
  const fake = standIn({ unowned: true });
  const opened = assert.rejects(fake.open(), /Starting WebKitWebDriver.*timed out/);
  await turn();
  fake.expire(15_000);
  await opened;
  assert.deepEqual(fake.requests, []);
  assert.deepEqual(fake.kills, ["SIGTERM"]);
  assertReleased(fake);
});

test("an asynchronous spawn error never starts HTTP or signals another process", async () => {
  const spawnError = new Error("fixture spawn failure");
  const fake = standIn({ spawnError });
  await assert.rejects(fake.open(), (error) => error === spawnError);
  assert.deepEqual(fake.requests, []);
  assert.deepEqual(fake.kills, []);
  assertReleased(fake);
});

test("normal startup preserves caller abort and idempotent close with no owned timers", async () => {
  const fake = standIn({ reply: (_, path) => (path.endsWith("/window") ? stalled() : undefined) });
  const app = await fake.open();
  assert.equal(app.driverPid, 42);
  assert.equal(fake.timers.size, 0);
  const caller = new AbortController();
  const failure = new DOMException("fixture deadline", "TimeoutError");
  const pending = assert.rejects(app.closeWindow(caller.signal), (error) => error === failure);
  await turn();
  caller.abort(failure);
  await pending;
  assert.equal(fake.requests.at(-1).signal.reason, failure);
  const ended = app.end();
  assert.equal(app.end(), ended);
  await ended;
  assert.equal(app.end(), ended);
  assert.equal(fake.requests.filter(({ method, path }) => method === "DELETE" && path === "/session/sample").length, 1);
  assert.deepEqual(fake.kills, ["SIGTERM"]);
  assertReleased(fake);
});

test("already-closed sessions are expected, but a stuck child still escalates and reports the failure", async () => {
  const fake = standIn({
    reply: (method) =>
      method === "DELETE" ? response({ error: "invalid session id", message: "" }, false) : undefined,
    ignoreTerm: true,
  });
  const app = await fake.open();
  const refused = assert.rejects(app.end(), /Waiting for WebKitWebDriver to exit timed out/);
  await turn();
  fake.expire(1_000);
  await refused;
  assert.deepEqual(fake.kills, ["SIGTERM", "SIGKILL"]);
  assertReleased(fake);
});
