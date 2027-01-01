import type { ChildProcessByStdio } from "node:child_process";
import type { Readable, Writable } from "node:stream";

type Child = ChildProcessByStdio<Writable, Readable, null>;

/** One Rust process, with one LF-terminated UTF-8 reply for each admitted call. */
export class Session {
  readonly #waiting: { resolve: (line: string) => void; reject: (error: Error) => void }[] = [];
  readonly #decoder = new TextDecoder("utf-8", { fatal: true });
  readonly #partial: Buffer[] = [];
  #ended?: Error;
  #ending = false;
  readonly closed: Promise<void>;

  constructor(private readonly process: Child) {
    this.closed = new Promise((resolve) => {
      process.once("close", (code) => {
        this.fail(new Error(`the Rust session ended with ${code}`), false);
        resolve();
      });
    });
    process.stdout.on("data", (chunk: Buffer) => {
      if (this.#ended) return;
      try {
        let from = 0;
        for (let lf = chunk.indexOf(10); lf !== -1; lf = chunk.indexOf(10, from)) {
          const entry = this.#waiting[0];
          if (!entry) throw new Error("the Rust session sent an unsolicited reply");
          const tail = chunk.subarray(from, lf);
          const frame = this.#partial.length === 0 ? tail : Buffer.concat([...this.#partial, tail]);
          const line = this.#decoder.decode(frame);
          this.#waiting.shift();
          this.#partial.length = 0;
          entry.resolve(line);
          from = lf + 1;
        }
        if (from < chunk.length) {
          if (!this.#waiting.length) throw new Error("the Rust session sent an unsolicited reply");
          this.#partial.push(chunk.subarray(from));
        }
      } catch {
        this.fail(new Error("the Rust session sent an invalid reply frame"));
      }
    });
    process.stdout.once("end", () => {
      if (this.#ended) return;
      const incomplete = this.#partial.length !== 0 || this.#waiting.length !== 0;
      this.fail(
        new Error(
          incomplete ? "the Rust session ended before completing its replies" : "the Rust session output ended",
        ),
        incomplete || !this.#ending,
      );
    });
    process.on("error", (error) => this.fail(error));
    process.stdin.on("error", (error) => this.fail(error));
    process.stdout.on("error", (error) => this.fail(error));
  }

  ask(line: string): Promise<string> {
    return new Promise((resolve, reject) => {
      if (this.#ended || this.#ending) return reject(this.#ended ?? new Error("the Rust session is closing"));
      this.#waiting.push({ resolve, reject });
      try {
        this.process.stdin.write(`${line}\n`, (error) => {
          if (error) this.fail(error);
        });
      } catch {
        this.fail(new Error("the Rust session input could not be written"));
      }
    });
  }

  end(): Promise<void> {
    if (!this.#ending) {
      this.#ending = true;
      this.process.stdin.end();
    }
    return this.closed;
  }

  private fail(error: Error, terminate = true): void {
    if (this.#ended) return;
    this.#ended = error;
    this.#partial.length = 0;
    for (const { reject } of this.#waiting.splice(0)) reject(error);
    if (terminate && this.process.exitCode === null && this.process.signalCode === null) this.process.kill();
  }
}

interface ChildSession {
  ask(line: string): Promise<string>;
  end(): Promise<void>;
  readonly closed: Promise<void>;
}

interface Entry {
  readonly ready: Promise<ChildSession>;
  pending: number;
}

export class PreviewBusy extends Error {}

/** Insertion order is admission recency. A retiring child still owns its successor's slot until close. */
export class PreviewSessions {
  readonly #entries = new Map<string, Entry>();
  #closed = false;

  async ask(client: string, line: string, create: () => ChildSession): Promise<string> {
    if (this.#closed) throw new Error("the session preview has shut down");
    let entry = this.#entries.get(client);
    if (entry && entry.pending >= 32) throw new PreviewBusy("The session has too many requests waiting.");
    if (!entry) {
      let previous: Promise<void> | undefined;
      if (this.#entries.size === 16) {
        const idle = [...this.#entries].find(([, candidate]) => candidate.pending === 0);
        if (!idle) throw new PreviewBusy("The preview has too many active clients.");
        const [id, retired] = idle;
        this.#entries.delete(id);
        previous = retired.ready.then((session) => session.end());
      }
      const owner: Entry = {
        ready: Promise.resolve(previous).then(() => {
          if (this.#closed) throw new Error("the session preview has shut down");
          const session = create();
          void session.closed.then(() => this.forget(client, owner));
          return session;
        }),
        pending: 0,
      };
      owner.ready.catch(() => this.forget(client, owner));
      entry = owner;
    }
    this.#entries.delete(client);
    this.#entries.set(client, entry);
    entry.pending += 1;
    try {
      return await (await entry.ready).ask(line);
    } finally {
      entry.pending -= 1;
    }
  }

  async end(): Promise<void> {
    this.#closed = true;
    const entries = [...this.#entries.values()];
    this.#entries.clear();
    await Promise.allSettled(entries.map(async ({ ready }) => (await ready).end()));
  }

  private forget(client: string, entry: Entry): void {
    if (this.#entries.get(client) === entry) this.#entries.delete(client);
  }
}
