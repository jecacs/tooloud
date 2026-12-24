import type { ImportPort, ImportReport, ImportStart, ImportUpload } from "./protocol.ts";

const CHUNK_BYTES = 64 * 1024;
const START_WAIT_MS = 10_000;
const POLL_MS = 100;

/** An obsolete native invoke or file read may finish later, after its local wait has already ended. */
async function whileImporting<T>(signal: AbortSignal, task: () => Promise<T>): Promise<T> {
  signal.throwIfAborted();
  let cancel!: () => void;
  const cancelled = new Promise<never>((_, reject) => {
    cancel = () => reject(signal.reason);
  });
  signal.addEventListener("abort", cancel, { once: true });
  try {
    const reply = (async () => task())();
    const result = await Promise.race([reply, cancelled]);
    signal.throwIfAborted();
    return result;
  } finally {
    signal.removeEventListener("abort", cancel);
  }
}

/** Bounds admission independently of the parser and the final installation decision. */
export async function startScore(call: ImportStart, port: ImportPort, controller: AbortController) {
  const { signal } = controller;
  const timer = setTimeout(
    () => controller.abort(new Error("The file upload did not start within 10 seconds. Choose a file to try again.")),
    START_WAIT_MS,
  );
  try {
    return await whileImporting(signal, () => {
      const reply = port.start(call, signal);
      // The scope may already have been cancelled. Retire this exact token if an old invoke answers anyway.
      void reply.then(({ token }) => (signal.aborted ? port.cancel({ token }) : undefined)).catch(() => {});
      return reply;
    });
  } finally {
    clearTimeout(timer);
  }
}

/** Reads only the bytes for the next request, after Rust has admitted this upload. */
export async function uploadScore(
  file: File,
  token: string,
  port: Pick<ImportUpload, "chunk">,
  signal: AbortSignal,
): Promise<void> {
  for (let offset = 0; offset < file.size; offset += CHUNK_BYTES) {
    signal.throwIfAborted();
    const end = Math.min(file.size, offset + CHUNK_BYTES);
    const bytes = new Uint8Array(await whileImporting(signal, () => file.slice(offset, end).arrayBuffer()));
    if (bytes.length !== end - offset) throw new Error("The score changed while it was being read.");
    let binary = "";
    for (let start = 0; start < bytes.length; start += 4096) {
      binary += String.fromCharCode(...bytes.subarray(start, start + 4096));
    }
    await whileImporting(signal, () => port.chunk(token, offset, btoa(binary), signal));
  }
  signal.throwIfAborted();
}

/** Finishes the upload and waits for the worker while leaving the session available to the musician. */
export async function reviewScore(
  token: string,
  port: Pick<ImportUpload, "finish" | "status">,
  signal: AbortSignal,
): Promise<ImportReport> {
  await whileImporting(signal, () => port.finish(token, signal));
  while (true) {
    const status = await whileImporting(signal, () => port.status(token, signal));
    if (status.state === "review") return status.report;
    if (status.state === "failed") throw new Error(status.message);
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await whileImporting(signal, () => new Promise<void>((resolve) => (timer = setTimeout(resolve, POLL_MS))));
    } finally {
      clearTimeout(timer);
    }
  }
}
