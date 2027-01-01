import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Preview } from "../playback/player.ts";
import { hasClickFields, invalidPractice, isRecord } from "../playback/practice.ts";
import type { Overview } from "./overview.ts";
import type { ImportAccepted, ImportStatus, Page, ProjectResult, SessionPort, Submitted } from "./protocol.ts";
import type { ScoreExportResult } from "./score-export.ts";

/** Rust answered that the call itself is wrong, for example because its session is closed. */
export class CallError extends Error {
  constructor(
    readonly reason: string,
    message: string,
  ) {
    super(message);
  }
}

const IMPORT_CALLS = {
  importStart: "import_start",
  importChunk: "import_chunk",
  importFinish: "import_finish",
  importStatus: "import_status",
  importCancel: "import_cancel",
  importAccept: "import_accept",
} as const;

type ImportCall = keyof typeof IMPORT_CALLS;
type Call = "open" | "read" | "overview" | "submit" | "preview" | "project" | "scoreExport" | ImportCall;
type Send = <T>(call: Call, body: object, signal?: AbortSignal) => Promise<T>;
const isImport = (call: Call): call is ImportCall => call in IMPORT_CALLS;

function badReadError(): CallError {
  return new CallError("badAnswer", "The score page returned an invalid error reply.");
}

/** A checked Read refusal must carry the actual diagnostic strings. */
function readError(raw: unknown): CallError {
  if (
    isRecord(raw) &&
    Object.hasOwn(raw, "reason") &&
    Object.hasOwn(raw, "message") &&
    typeof raw.reason === "string" &&
    raw.reason.trim() &&
    typeof raw.message === "string" &&
    raw.message.trim()
  ) {
    return new CallError(raw.reason, raw.message);
  }
  return badReadError();
}

/** The native window asks Rust directly. */
const native: Send = async <T>(call: Call, body: object) => {
  try {
    return await invoke<T>(isImport(call) ? IMPORT_CALLS[call] : call === "scoreExport" ? "score_export" : call, {
      call: body,
    });
  } catch (error) {
    if (call === "read") {
      if (isRecord(error) && "reason" in error) throw readError(error);
      throw error;
    }
    const known = error as { reason?: unknown; message?: unknown };
    if (typeof known?.reason === "string") throw new CallError(known.reason, String(known.message));
    throw error;
  }
};

/**
 * The browser preview sends the same calls as JSON lines to the same Rust
 * session, through the development server. See vite.config.ts.
 */
function preview(client: string): Send {
  return async <T>(call: Call, body: object, signal?: AbortSignal) => {
    const response = await fetch(isImport(call) ? "/session/import" : "/session", {
      method: "POST",
      headers: { "x-client": client },
      body: JSON.stringify({ call, ...body }),
      signal: signal ?? null,
    });
    if (!response.ok) throw new Error(await response.text());
    const received: unknown = await response.json();
    if (call === "read" && isRecord(received) && Object.hasOwn(received, "error")) {
      if (Object.keys(received).length !== 1) throw badReadError();
      throw readError(received.error);
    }
    if (call === "preview" && (!isRecord(received) || hasClickFields(received))) throw invalidPractice();
    if (
      call === "scoreExport" &&
      (!isRecord(received) ||
        Object.keys(received).length !== 1 ||
        !(Object.hasOwn(received, "ok") || Object.hasOwn(received, "error")))
    )
      throw new Error("The score export reply was invalid.");
    const answer = received as { ok: T } | { error: { reason: string; message: string } };
    if ("error" in answer) throw new CallError(answer.error.reason, answer.error.message);
    if (
      call === "preview" &&
      (!Object.hasOwn(answer, "ok") || Object.hasOwn(answer, "practice") || Object.hasOwn(answer, "phase"))
    ) {
      throw invalidPractice();
    }
    return answer.ok;
  };
}

/** Connects the editor to the one Rust session behind this window. */
export function connect(): SessionPort {
  const desktop = isTauri();
  const send = desktop ? native : preview(crypto.randomUUID());
  return {
    open: (score, page, documentOperation) => send<Page>("open", { score, page, documentOperation }),
    read: (session, page) => send<Page>("read", { session, page }),
    overview: (call, signal) => send<Overview>("overview", call, signal),
    submit: (intent, page) => send<Submitted>("submit", { intent, page }),
    preview: (call) => send<Preview>("preview", call),
    project: (call) => send<ProjectResult>("project", call),
    scoreExport: (call) => send<ScoreExportResult>("scoreExport", call),
    scoreExportFolder: desktop ? "homeExports" : "previewExports",
    imports: {
      start: (call, signal) => send<{ token: string }>("importStart", call, signal),
      chunk: (token, offset, data, signal) => send<void>("importChunk", { token, offset, data }, signal),
      finish: (token, signal) => send<void>("importFinish", { token }, signal),
      status: (token, signal) => send<ImportStatus>("importStatus", { token }, signal),
      cancel: (call) => send<void>("importCancel", call),
      accept: (token, operation) => send<ImportAccepted>("importAccept", { token, operation }),
    },
  };
}
