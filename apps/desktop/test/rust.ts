import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import type { Overview, OverviewCall } from "../src/session/overview.ts";
import { CallError } from "../src/session/port.ts";
import type { Page, SessionPort, Submitted } from "../src/session/protocol.ts";

export const SESSION = fileURLToPath(new URL("../session", import.meta.url));

export interface RustPort extends SessionPort {
  overview(call: OverviewCall): Promise<Overview>;
  end(): void;
}

/** Starts the real Rust session as a process of its own. */
export function startRust(): RustPort {
  const child = spawn(`${SESSION}/target/debug/session-stdio`, [], { stdio: ["pipe", "pipe", "inherit"] });
  const waiting: ((line: string) => void)[] = [];
  createInterface({ input: child.stdout }).on("line", (line) => waiting.shift()?.(line));
  const send = async <T>(call: string, body: object): Promise<T> => {
    const line = await new Promise<string>((resolve) => {
      waiting.push(resolve);
      child.stdin.write(`${JSON.stringify({ call, ...body })}\n`);
    });
    const answer = JSON.parse(line);
    if (answer.error) throw new CallError(answer.error.reason, answer.error.message);
    return answer.ok;
  };
  return {
    open: (score, page) => send<Page>("open", { score, page }),
    read: (session, page) => send<Page>("read", { session, page }),
    overview: (call) => send<Overview>("overview", call),
    submit: (intent, page) => send<Submitted>("submit", { intent, page }),
    end: () => child.stdin.end(),
  };
}
