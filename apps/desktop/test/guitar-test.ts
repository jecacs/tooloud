import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { type Editor, type EditorState, openingPage } from "../src/editor/editor.ts";
import type { Overview } from "../src/session/overview.ts";
import { CallError } from "../src/session/port.ts";
import type {
  Page,
  PageRequest,
  ProjectCall,
  ProjectResult,
  StructureAction,
  Submitted,
} from "../src/session/protocol.ts";
import { type RustPort, SESSION } from "./rust.ts";

export function state(editor: Editor): EditorState {
  const current = editor.state();
  if (!current) throw new Error("Missing open score.");
  return current;
}

export const operation = () => randomUUID().replaceAll("-", "");

export async function structure(editor: Editor, action: StructureAction) {
  const draft = editor.beginStructure(state(editor), action);
  if (!draft) throw new Error(`Missing structure draft for ${action.do}.`);
  return { draft, result: await editor.applyStructure(draft, () => true) };
}

export async function enterFret(editor: Editor, fret: number) {
  for (const digit of String(fret)) await editor.perform({ do: "digit", digit: Number(digit) });
  await editor.perform({ do: "confirm" });
}

export function requestFor(page: Page): PageRequest {
  const stop = page.stops[page.caret];
  if (!stop) throw new Error("Missing current stop.");
  return {
    ...openingPage(),
    first: page.score.measures[0]?.number ?? 1,
    staff: page.staff,
    voice: page.voice,
    caret: { measure: stop.measure, onset: stop.onset },
  };
}

export interface ManagedRust extends RustPort {
  project(request: ProjectCall): Promise<ProjectResult>;
  readonly exited: Promise<unknown>;
}

/** This Rust process uses only the supplied empty, private test library. */
export function startManagedRust(library: string): ManagedRust {
  const child = spawn(`${SESSION}/target/debug/session-stdio`, ["--preview-namespace", randomUUID()], {
    stdio: ["pipe", "pipe", "inherit"],
    env: { ...process.env, TOO_LOUD_PREVIEW_LIBRARY: library },
  });
  const exited = once(child, "exit");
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
    open: (score, page, documentOperation) => send<Page>("open", { score, page, documentOperation }),
    read: (session, page) => send<Page>("read", { session, page }),
    overview: (call) => send<Overview>("overview", call),
    submit: (intent, page) => send<Submitted>("submit", { intent, page }),
    project: (request) => send<ProjectResult>("project", request),
    end: () => child.stdin.end(),
    exited,
  };
}

export function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((accept, refuse) => {
    resolve = accept;
    reject = refuse;
  });
  return { promise, resolve, reject };
}
