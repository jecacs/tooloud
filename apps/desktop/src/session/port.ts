import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Page, SessionPort, Submitted } from "./protocol.ts";

/** Rust answered that the call itself is wrong, for example because its session is closed. */
export class CallError extends Error {
  constructor(
    readonly reason: string,
    message: string,
  ) {
    super(message);
  }
}

type Send = <T>(call: "open" | "read" | "submit" | "close", body: object) => Promise<T>;

/** The native window asks Rust directly. */
const native: Send = async <T>(call: string, body: object) => {
  try {
    return await invoke<T>(call, { call: body });
  } catch (error) {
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
  return async <T>(call: string, body: object) => {
    const response = await fetch("/session", {
      method: "POST",
      headers: { "x-client": client },
      body: JSON.stringify({ call, ...body }),
    });
    if (!response.ok) throw new Error(await response.text());
    const answer = (await response.json()) as { ok: T } | { error: { reason: string; message: string } };
    if ("error" in answer) throw new CallError(answer.error.reason, answer.error.message);
    return answer.ok;
  };
}

/** Connects the editor to the one Rust session behind this window. */
export function connect(): SessionPort {
  const send = isTauri() ? native : preview(crypto.randomUUID());
  return {
    open: (score, page) => send<Page>("open", { score, page }),
    read: (session, page) => send<Page>("read", { session, page }),
    submit: (intent, page) => send<Submitted>("submit", { intent, page }),
    close: async (session) => {
      await send("close", { session });
    },
  };
}
