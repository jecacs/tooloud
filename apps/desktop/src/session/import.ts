import type { ImportReport, ImportUpload } from "./protocol.ts";

const CHUNK_BYTES = 64 * 1024;
const POLL_MS = 100;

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
    const bytes = new Uint8Array(await file.slice(offset, end).arrayBuffer());
    signal.throwIfAborted();
    if (bytes.length !== end - offset) throw new Error("The score changed while it was being read.");
    let binary = "";
    for (let start = 0; start < bytes.length; start += 4096) {
      binary += String.fromCharCode(...bytes.subarray(start, start + 4096));
    }
    await port.chunk(token, offset, btoa(binary));
  }
  signal.throwIfAborted();
}

/** Waits for the worker while leaving the session available to the musician. */
export async function reviewScore(
  token: string,
  port: Pick<ImportUpload, "status">,
  signal: AbortSignal,
): Promise<ImportReport> {
  while (true) {
    signal.throwIfAborted();
    const status = await port.status(token);
    signal.throwIfAborted();
    if (status.state === "review") return status.report;
    if (status.state === "failed") throw new Error(status.message);
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
}
