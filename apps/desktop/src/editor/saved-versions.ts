import { PROJECT_REPLY_MS, type SavedVersionComparison, type SavedVersionList } from "../session/protocol.ts";
import {
  SAVED_HISTORY_TIMEOUT,
  SAVED_VERSION_PAGE_SIZE,
  type SavedVersionReads,
} from "../session/saved-version-reads.ts";

interface SavedVersionTarget {
  readonly session: string;
  readonly revision: string;
}

export type SavedVersionSide = "before" | "after";

interface Selection {
  readonly id: string;
  readonly number: number;
}

export interface RestoreSelection extends SavedVersionTarget {
  readonly source: Selection;
  readonly head: string;
}

export interface RestoreConfirmation {
  readonly current: () => boolean;
  readonly cancel: () => void;
  /** Recheck the panel before the owner synchronously checks and takes the write. */
  readonly confirm: (accept: (selection: RestoreSelection) => void) => void;
}

interface PanelState {
  readonly page: SavedVersionList | null;
  readonly pageNumber: number;
  readonly before: Selection | null;
  readonly after: Selection | null;
  readonly comparison: SavedVersionComparison | null;
  readonly loading: "page" | "comparison" | null;
  readonly error: string | null;
}

const EMPTY: PanelState = {
  page: null,
  pageNumber: 1,
  before: null,
  after: null,
  comparison: null,
  loading: null,
  error: null,
};
const MAX_CURSOR_CHECKPOINTS = 20;
const NEW_HEAD = "The latest Save changed. Refresh the list of Saves.";

export function savedVersionNumber(pageNumber: number, index: number): number {
  return (pageNumber - 1) * SAVED_VERSION_PAGE_SIZE + index + 1;
}

/** One mounted history view with an immutable session and revision, plus a live ownership check. */
export class SavedVersions {
  readonly #reads: SavedVersionReads;
  readonly #target: SavedVersionTarget;
  readonly #ownsView: () => boolean;
  readonly #listed: ((page: SavedVersionList) => void) | undefined;
  readonly #listeners = new Set<() => void>();
  readonly #cursors = new Map<number, string>();
  #state = EMPTY;
  #intent: AbortController | null = null;

  constructor(
    reads: SavedVersionReads,
    target: SavedVersionTarget,
    ownsView: () => boolean,
    listed?: (page: SavedVersionList) => void,
  ) {
    this.#reads = reads;
    this.#target = target;
    this.#ownsView = ownsView;
    this.#listed = listed;
  }

  state = (): PanelState => this.#state;

  current = (): boolean => this.#ownsView();

  restoreSelection(): RestoreSelection | null {
    const { page, before, loading } = this.#state;
    if (!this.current() || !page?.head || !before || loading === "page") return null;
    return Object.freeze({ ...this.#target, source: before, head: page.head });
  }

  prepareRestore(selection: RestoreSelection): RestoreConfirmation | null {
    let decided = false;
    const current = () => {
      if (decided) return false;
      const live = this.restoreSelection();
      return (
        live?.source === selection.source &&
        live.head === selection.head &&
        live.session === selection.session &&
        live.revision === selection.revision
      );
    };
    if (!current()) return null;
    return {
      current,
      cancel: () => {
        decided = true;
      },
      confirm: (accept) => {
        const valid = current();
        decided = true;
        if (valid) accept(selection);
      },
    };
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  cancel(): void {
    const intent = this.#intent;
    this.#intent = null;
    intent?.abort();
  }

  async refresh(): Promise<void> {
    if (!this.current()) return;
    this.#cursors.clear();
    await this.#pageAt(1, undefined, { ...EMPTY, loading: "page" });
  }

  async navigate(direction: -1 | 1): Promise<void> {
    if (!this.current()) return;
    const { page, pageNumber, loading } = this.#state;
    if (!page?.head || loading === "page" || (direction === -1 ? pageNumber === 1 : page.nextCursor === null)) return;
    await this.#pageAt(pageNumber + direction, page.head, {
      ...this.#state,
      loading: "page",
      comparison: null,
      error: null,
    });
  }

  select(side: SavedVersionSide, id: string): void {
    if (!this.current()) return;
    const { page, pageNumber, loading } = this.#state;
    if (!page || loading === "page" || id === this.#state[side]?.id) return;
    const index = page.versions.indexOf(id);
    if (id !== "" && index < 0) return;
    this.cancel();
    const selection = id === "" ? null : Object.freeze({ id, number: savedVersionNumber(pageNumber, index) });
    this.#publish({ ...this.#state, [side]: selection, loading: null, comparison: null, error: null });
  }

  async compare(): Promise<void> {
    if (!this.current()) return;
    const { page, before, after, loading } = this.#state;
    if (!page?.head || !before || !after || loading) return;
    const intent = this.#start();
    this.#publish({ ...this.#state, loading: "comparison", comparison: null, error: null });
    const answer = await this.#reads.read(
      { ...this.#target, action: "compareVersions", head: page.head, before: before.id, after: after.id },
      intent.signal,
      () => this.#currentIntent(intent),
    );
    if (!this.#currentIntent(intent)) return;
    if (answer.kind === "versionComparison") this.#finish({ comparison: answer });
    else if (answer.kind === "error") this.#fault(answer.message, answer.invalidate);
    else this.#finish({});
  }

  #publish(state: PanelState): void {
    this.#state = state;
    for (const listener of this.#listeners) listener();
  }

  #start(): AbortController {
    const intent = new AbortController();
    this.#intent = intent;
    return intent;
  }

  #currentIntent(intent: AbortController): boolean {
    return this.#intent === intent && this.current();
  }

  #finish(fields: Partial<PanelState>): void {
    this.#intent = null;
    this.#publish({ ...this.#state, loading: null, ...fields });
  }

  #fault(message: string, invalidate?: true): void {
    if (invalidate) {
      this.#cursors.clear();
      this.#finish({ ...EMPTY, error: message });
    } else {
      this.#finish({ error: message });
    }
  }

  #rememberCursor(pageNumber: number, cursor: string): void {
    this.#cursors.delete(pageNumber);
    this.#cursors.set(pageNumber, cursor);
    if (this.#cursors.size > MAX_CURSOR_CHECKPOINTS) {
      const oldest = this.#cursors.keys().next().value;
      if (oldest !== undefined) this.#cursors.delete(oldest);
    }
  }

  async #pageAt(destination: number, head: string | undefined, loading: PanelState): Promise<void> {
    const deadline = performance.now() + PROJECT_REPLY_MS;
    this.cancel();
    const intent = this.#start();
    this.#publish(loading);
    // The host walks forward. Retain a small set of cursors and replay from the nearest
    // earlier checkpoint for older destinations. Page contents are never accumulated.
    let number = 1;
    let cursor: string | undefined;
    for (const [checkpoint, start] of this.#cursors) {
      if (checkpoint <= destination && checkpoint > number) {
        number = checkpoint;
        cursor = start;
      }
    }

    while (this.#currentIntent(intent)) {
      const action = { ...this.#target, action: "listVersions" } as const;
      const call = cursor && head ? { ...action, cursor, head } : action;
      const answer = await this.#reads.read(call, intent.signal, () => this.#currentIntent(intent), deadline);
      if (!this.#currentIntent(intent)) return;
      if (performance.now() >= deadline) {
        this.#fault(SAVED_HISTORY_TIMEOUT);
        return;
      }
      if (answer.kind !== "versions") {
        if (answer.kind === "error") this.#fault(answer.message, answer.invalidate);
        else this.#finish({});
        return;
      }
      if (head !== undefined && answer.head !== head) {
        this.#fault(NEW_HEAD, true);
        return;
      }
      if (answer.nextCursor) this.#rememberCursor(number + 1, answer.nextCursor);
      if (number === destination) {
        this.#finish({ page: answer, pageNumber: destination });
        if (destination === 1 && this.current()) this.#listed?.(answer);
        return;
      }
      if (!answer.nextCursor || !answer.head) {
        this.#fault(NEW_HEAD, true);
        return;
      }
      cursor = answer.nextCursor;
      head = answer.head;
      number += 1;
    }
  }
}
