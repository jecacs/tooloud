import type { BeatClipboard, SessionPort } from "../session/protocol.ts";

export interface ClipboardTransfer {
  readonly kind: "bars" | "beats";
  readonly owner: symbol;
}

type ClipboardPreference =
  | { readonly kind: "beats" }
  | { readonly kind: "bars"; readonly owner: symbol; readonly session: string; readonly token: string };

/** A port is shared by the document editors of a single window. Keep only status, not music or editor instances. */
class PassageClipboard {
  #pending: ClipboardTransfer | null = null;
  #beats: BeatClipboard | null = null;
  #previous: string | null = null;
  #preference: ClipboardPreference | null = null;
  readonly #listeners = new Set<() => void>();

  get pending(): ClipboardTransfer | null {
    return this.#pending;
  }

  get beats(): BeatClipboard | null {
    return this.#beats?.token === this.#previous ? this.#beats : null;
  }

  get previous(): string | null {
    return this.#previous;
  }

  /** A checked mismatch supplies the compare token for a new transfer, but grants no Paste authority. */
  observe(expected: string | null, actual: BeatClipboard | null): void {
    const token = actual?.token ?? null;
    if (this.#previous !== expected || this.#previous === token) return;
    this.#previous = token;
    this.#notify();
  }

  /** Keep Paste on the beat route until a later transfer installs music the editor can use. */
  fenceBeatPaste(): void {
    this.#beats = null;
    this.#preference = { kind: "beats" };
    this.#notify();
  }

  get prefersBeats(): boolean {
    return (this.#pending ?? this.#preference)?.kind === "beats";
  }

  allowsBareBars(owner: symbol, session: string, token: string | null): boolean {
    const preference = this.#preference;
    if (preference?.kind === "beats") return this.beats !== null;
    return (
      preference?.kind !== "bars" ||
      (preference.owner === owner && preference.session === session && preference.token === token)
    );
  }

  subscribe(listener: () => void): () => void {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  }

  begin(transfer: ClipboardTransfer): boolean {
    if (this.#pending) return false;
    this.#pending = transfer;
    this.#notify();
    return true;
  }

  finish(
    transfer: ClipboardTransfer,
    installed?: BeatClipboard | { readonly session: string; readonly token: string },
  ): void {
    if (this.#pending !== transfer) return;
    if (installed && "count" in installed) {
      this.#beats = installed;
      this.#previous = installed.token;
      this.#preference = { kind: "beats" };
    } else if (installed) {
      this.#preference = { kind: "bars", owner: transfer.owner, ...installed };
    }
    this.#pending = null;
    this.#notify();
  }

  #notify(): void {
    for (const listener of this.#listeners) listener();
  }
}

const clipboards = new WeakMap<SessionPort, PassageClipboard>();

export function passageClipboard(port: SessionPort): PassageClipboard {
  const current = clipboards.get(port);
  if (current) return current;
  const clipboard = new PassageClipboard();
  clipboards.set(port, clipboard);
  return clipboard;
}
