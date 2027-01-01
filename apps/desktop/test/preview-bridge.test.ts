import { EventEmitter, once } from "node:events";
import { PassThrough, Writable } from "node:stream";
import { createServer } from "vite";
import { expect, test, vi } from "vitest";
import { PreviewBusy, PreviewSessions, Session } from "../preview-session.ts";
import { sessionPreview } from "../vite.config.ts";

function child(failWrite = false) {
  const stdout = new PassThrough();
  const writes: string[] = [];
  const stdin = new Writable({
    write(chunk, _encoding, callback) {
      writes.push(chunk.toString());
      callback(failWrite ? new Error("test write failure") : undefined);
    },
  });
  const process = Object.assign(new EventEmitter(), {
    stdout,
    stdin,
    exitCode: null,
    signalCode: null,
    kill: vi.fn(),
  });
  const session = new Session(process as unknown as ConstructorParameters<typeof Session>[0]);
  return { process, session, stdout, stdin, writes };
}

test("one UTF-8 LF frame settles one FIFO entry across any byte split", async () => {
  const { session, stdout, process } = child();
  const report = JSON.stringify({ ok: { name: "One\u2028Two\u2029🎸.musicxml" } });
  const read = JSON.stringify({ error: { reason: "closedSession" } });
  const first = session.ask("importStatus");
  const second = session.ask("read");
  const bytes = Buffer.from(`${report}\n${read}\n`);
  const split = bytes.indexOf(Buffer.from("🎸")) + 2;
  for (const byte of bytes.subarray(0, split)) stdout.write(Buffer.of(byte));
  stdout.write(bytes.subarray(split));
  await expect(Promise.all([first, second])).resolves.toEqual([report, read]);
  expect(process.kill).not.toHaveBeenCalled();
});

test.each(["partial EOF", "fatal UTF-8", "failed input", "failed child"] as const)(
  "fails all owed replies on %s",
  async (fault) => {
    const { session, stdout, process } = child(fault === "failed input");
    const settled = Promise.allSettled([session.ask("read"), session.ask("importStatus")]);
    switch (fault) {
      case "partial EOF":
        stdout.end('{"ok":');
        break;
      case "fatal UTF-8":
        stdout.write(Buffer.from([0xc3, 0x28, 10]));
        break;
      case "failed child":
        process.emit("error", new Error("test child failure"));
        break;
      case "failed input":
        break;
    }
    expect(await settled).toMatchObject([{ status: "rejected" }, { status: "rejected" }]);
    await expect(session.ask("next")).rejects.toThrow();
    expect(process.kill).toHaveBeenCalledOnce();
  },
);

test("an unsolicited reply retires the child before a subsequent ask", async () => {
  const { session, stdout, process } = child();
  stdout.write('{"ok":null}\n');
  await expect(session.ask("read")).rejects.toThrow(/invalid reply frame/);
  expect(process.kill).toHaveBeenCalledOnce();
});

test("an unsolicited fragment cannot become the reply to a later request", async () => {
  const { session, stdout, process, writes } = child();
  stdout.write('{"ok":');
  const later = session.ask("read");
  stdout.write("1}\n");
  await expect(later).rejects.toThrow(/invalid reply frame/);
  expect(writes).toEqual([]);
  expect(process.kill).toHaveBeenCalledOnce();
});

test("a valid coalesced reply cannot leave an unowned fragment behind", async () => {
  const { session, stdout, writes } = child();
  const earlier = session.ask("read");
  stdout.write('{"ok":"earlier"}\n{"ok":');
  await expect(earlier).resolves.toBe('{"ok":"earlier"}');
  const later = session.ask("importStatus");
  stdout.write("2}\n");
  await expect(later).rejects.toThrow(/invalid reply frame/);
  expect(writes).toEqual(["read\n"]);
});

test.each([false, true])("stdout EOF fences an idle child before close (intentional %s)", async (intentional) => {
  const { session, stdout, process, writes } = child();
  const retired = intentional ? session.end() : session.closed;
  const finished = vi.fn();
  void retired.then(finished);
  const eof = once(stdout, "end");
  stdout.resume();
  stdout.end();
  await eof;

  const later = Promise.allSettled([session.ask("read")]);
  await turn();
  expect(writes).toEqual([]);
  expect(finished).not.toHaveBeenCalled();
  expect(await later).toMatchObject([{ status: "rejected", reason: { message: expect.stringMatching(/ended/) } }]);
  expect(process.kill).toHaveBeenCalledTimes(intentional ? 0 : 1);
  process.emit("close", 0);
  await retired;
  expect(finished).toHaveBeenCalledOnce();
  expect(process.kill).toHaveBeenCalledTimes(intentional ? 0 : 1);
});

test("a corrupt frame fails its own and later requests after a valid coalesced reply", async () => {
  const { session, stdout } = child();
  const settled = Promise.allSettled([session.ask("read"), session.ask("importStatus"), session.ask("next")]);
  stdout.write(Buffer.concat([Buffer.from('{"ok":1}\n'), Buffer.from([0xc3, 0x28, 10])]));
  expect(await settled).toMatchObject([
    { status: "fulfilled", value: '{"ok":1}' },
    { status: "rejected" },
    { status: "rejected" },
  ]);
});

class Fixture {
  close!: () => void;
  readonly closed = new Promise<void>((resolve) => {
    this.close = resolve;
  });
  readonly waiting: (() => void)[] = [];
  readonly end = vi.fn(() => this.closed);

  constructor(readonly id: string) {}

  async ask(line: string) {
    if (line === "held") await new Promise<void>((resolve) => this.waiting.push(resolve));
    return `${this.id}:${line}`;
  }
}

function pool() {
  const sessions = new PreviewSessions();
  const children: Fixture[] = [];
  const ask = (id: string, line = "read") =>
    sessions.ask(id, line, () => {
      const child = new Fixture(id);
      children.push(child);
      return child;
    });
  return { sessions, children, ask };
}

const turn = () => new Promise<void>((resolve) => setImmediate(resolve));

test("protects the oldest admitted request and reserves every slot until its idle child exits", async () => {
  const { sessions, children, ask } = pool();
  const hot = ask("hot", "held");
  for (let n = 0; n < 15; n++) await ask(String(n));
  expect(children[0]?.waiting).toHaveLength(1);
  const first = ask("first");
  const second = ask("second");
  await turn();
  expect(children).toHaveLength(16);
  expect(children[0]?.end).not.toHaveBeenCalled();
  expect(children[1]?.end).toHaveBeenCalledOnce();
  expect(children[2]?.end).toHaveBeenCalledOnce();
  children[1]?.close();
  await expect(first).resolves.toBe("first:read");
  children[2]?.close();
  await expect(second).resolves.toBe("second:read");
  children[0]?.waiting[0]?.();
  await expect(hot).resolves.toBe("hot:held");
  const ended = sessions.end();
  for (const child of children) child.close();
  await ended;
  expect(children.every((child) => child.end.mock.calls.length === 1)).toBe(true);
  await expect(ask("new")).rejects.toThrow(/shut down/);
});

test("refuses entirely protected capacity and an overfull queue without refreshing the overloaded client", async () => {
  const { children, ask } = pool();
  const saturated = Array.from({ length: 32 }, () => ask("first", "held"));
  const other = Array.from({ length: 15 }, (_, n) => ask(String(n), "held"));
  await turn();
  expect(children[0]?.waiting).toHaveLength(32);
  await expect(ask("first")).rejects.toThrow(/requests waiting/);
  await expect(ask("extra")).rejects.toBeInstanceOf(PreviewBusy);
  expect(children).toHaveLength(16);
  expect(children.every((child) => child.end.mock.calls.length === 0)).toBe(true);
  for (const child of children) for (const reply of child.waiting) reply();
  await Promise.all([...saturated, ...other]);
  const retried = ask("extra");
  await turn();
  expect(children[0]?.end).toHaveBeenCalledOnce();
  children[0]?.close();
  await expect(retried).resolves.toBe("extra:read");
});

test("a retiring child's close cannot remove a new child reacquired under the same key", async () => {
  const sessions = new PreviewSessions();
  const children: ReturnType<typeof child>[] = [];
  const live = new Set<number>();
  const ask = (key: string) =>
    sessions.ask(key, key, () => {
      const created = child();
      const id = children.push(created) - 1;
      live.add(id);
      expect(live.size).toBeLessThanOrEqual(16);
      created.process.once("close", () => live.delete(id));
      return created.session;
    });
  const get = (index: number) => {
    const found = children[index];
    if (!found) throw new Error(`Missing child ${index}`);
    return found;
  };
  const reply = (index: number) => get(index).stdout.write(`reply-${index}\n`);
  const close = async (index: number) => {
    const { stdout, process } = get(index);
    const ended = once(stdout, "end");
    stdout.end();
    await ended;
    process.emit("close", 0);
  };
  const oldest = ask("oldest");
  const others = Array.from({ length: 15 }, (_, index) => ask(String(index)));
  await turn();
  expect(children).toHaveLength(16);
  for (const [index] of children.entries()) reply(index);
  await expect(oldest).resolves.toBe("reply-0");
  await Promise.all(others);

  const successor = ask("new");
  const reacquired = ask("oldest");
  await turn();
  expect(children).toHaveLength(16);
  expect(get(0).stdin.writableEnded).toBe(true);
  expect(get(1).stdin.writableEnded).toBe(true);
  get(0).process.emit("error", new Error("old child error before close"));
  await close(1);
  await turn();
  expect(children).toHaveLength(17);
  expect(live.size).toBe(16);
  expect(get(16).writes).toEqual(["oldest\n"]);

  await close(0);
  await turn();
  expect(children).toHaveLength(18);
  expect(live.size).toBe(16);
  const same = ask("oldest");
  await turn();
  expect(get(16).writes).toEqual(["oldest\n", "oldest\n"]);
  reply(16);
  get(16).stdout.write("distinct-following-reply\n");
  reply(17);
  await expect(reacquired).resolves.toBe("reply-16");
  await expect(same).resolves.toBe("distinct-following-reply");
  await expect(successor).resolves.toBe("reply-17");
  expect(children).toHaveLength(18);
  const ended = sessions.end();
  for (const remaining of [...live]) await close(remaining);
  await ended;
  expect(live.size).toBe(0);
});

test("HTTP disconnect after admission leaves the owed FIFO entry and protects its slot", async () => {
  const children: ReturnType<typeof child>[] = [];
  const requests = new AbortController();
  const first = new AbortController();
  let closed!: () => void;
  const disconnected = new Promise<void>((res) => {
    closed = res;
  });
  const server = await createServer({
    configFile: false,
    logLevel: "error",
    server: { host: "127.0.0.1", port: 0, hmr: false, watch: null },
    plugins: [
      {
        name: "observe-held-http-response",
        configureServer(server) {
          server.middlewares.use((_request, response, next) => {
            if (_request.headers["x-probe"] === "first") response.once("close", closed);
            next();
          });
        },
      },
      sessionPreview({
        build: async () => {},
        start: () => {
          const created = child();
          children.push(created);
          return created.session;
        },
      }),
    ],
  });
  try {
    await server.listen();
    const url = server.resolvedUrls?.local[0];
    if (!url) throw new Error("Missing HTTP fixture address");
    const send = (client: string, body: string, probe = false) =>
      fetch(new URL("/session", url), {
        method: "POST",
        headers: { "x-client": client, ...(probe ? { "x-probe": "first" } : {}) },
        body,
        signal: probe ? AbortSignal.any([first.signal, requests.signal]) : requests.signal,
      });
    const lost = Promise.allSettled([send("same", "lost", true)]);
    await expect.poll(() => children[0]?.writes).toEqual(["lost\n"]);
    const others = Promise.allSettled(Array.from({ length: 15 }, (_, n) => send(String(n), "retain")));
    await expect.poll(() => children.flatMap(({ writes }) => writes)).toHaveLength(16);
    first.abort();
    await disconnected;
    expect(await lost).toMatchObject([{ status: "rejected", reason: { name: "AbortError" } }]);

    const denied = await send("extra", "too many");
    expect(denied.status).toBe(429);
    expect(await denied.text()).toMatch(/too many active clients/);
    expect(children).toHaveLength(16);
    expect(children.flatMap(({ writes }) => writes)).toHaveLength(16);
    expect(children.every(({ stdin }) => !stdin.writableEnded)).toBe(true);
    const original = children[0];
    if (!original) throw new Error("Missing original child");
    const next = send("same", "second");
    void next.catch(() => {});
    await expect.poll(() => original.writes).toEqual(["lost\n", "second\n"]);
    original.stdout.write('{"ok":"discarded first reply"}\n');
    await turn();
    original.stdout.write('{"ok":"second reply"}\n');
    expect(await (await next).json()).toEqual({ ok: "second reply" });

    const retry = send("extra", "retry");
    void retry.catch(() => {});
    await expect.poll(() => original.stdin.writableEnded).toBe(true);
    expect(children).toHaveLength(16);
    expect(original.process.kill).not.toHaveBeenCalled();
    const eof = once(original.stdout, "end");
    original.stdout.end();
    await eof;
    expect(children).toHaveLength(16);
    original.process.emit("close", 0);
    await expect.poll(() => children[16]?.writes).toEqual(["retry\n"]);
    children[16]?.stdout.write('{"ok":"fresh namespace"}\n');
    expect(await (await retry).json()).toEqual({ ok: "fresh namespace" });
    for (const active of children.slice(1, 16)) active.stdout.write('{"ok":"retained"}\n');
    for (const outcome of await others) {
      expect(outcome).toMatchObject({ status: "fulfilled", value: { status: 200 } });
      if (outcome.status === "fulfilled") expect(await outcome.value.json()).toEqual({ ok: "retained" });
    }
    const shutdown = server.close();
    await expect.poll(() => children.every(({ stdin }) => stdin.writableEnded)).toBe(true);
    for (const active of children.slice(1)) active.process.emit("close", 0);
    await shutdown;
    await Promise.all(children.map(({ session }) => session.closed));
    expect(children).toHaveLength(17);
    expect(children.every(({ process }) => process.kill.mock.calls.length === 0)).toBe(true);
  } finally {
    requests.abort();
    for (const { process } of children) process.emit("close", 0);
    await server.close();
  }
});
