import {
  confirmsBassOpening,
  type DocumentLifecycle,
  Editor,
  openingPage,
  withinProjectWait,
} from "../editor/editor.ts";
import { CallError } from "../session/port.ts";
import type { Page, ScoreChoice, SessionPort } from "../session/protocol.ts";
import { SCORES } from "./score-examples.ts";

export const NORMAL_SIZE = 2;

export interface DocumentView {
  size: number;
  fixedPage: boolean;
  scroll: { readonly left: number; readonly top: number } | null;
}

interface ScoreDocument {
  readonly id: string;
  readonly editor: Editor;
  readonly view: DocumentView;
  readonly defaultTitle: string;
  readonly unsubscribe: () => void;
}

type Decision = "save" | "discard" | "leave" | "cancel";
type Disposition = Exclude<Decision, "cancel"> | "clean";

interface ClosePlan {
  readonly targets: readonly ScoreDocument[];
  readonly quit: boolean;
  readonly choices: Map<ScoreDocument, Disposition>;
  next: number;
  saved: boolean;
}

interface ClosePrompt {
  readonly id: string;
  readonly title: string;
  readonly uncertain: boolean;
}

export interface DeskState {
  readonly active: ScoreDocument | null;
  readonly focusScore: boolean;
  readonly activation: number;
  readonly items: readonly { readonly id: string; readonly title: string; readonly dirty: boolean }[];
  readonly opening: boolean;
  readonly closing: boolean;
  readonly checkingOpen: boolean;
  readonly checkingClose: boolean;
  readonly prompt: ClosePrompt | null;
  readonly error: string | null;
}

type WindowGuard = (nativeClose: boolean) => string | (() => void) | null;

const messageOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

function titleOf(document: ScoreDocument): string {
  const page = document.editor.state()?.page;
  return page?.songMetadata?.title || (page?.project ? `Project ${page.project.id}` : document.defaultTitle);
}

function dirty(document: ScoreDocument): boolean {
  const page = document.editor.state()?.page;
  return page?.project?.dirty ?? page?.scratchDirty ?? false;
}

/** One window and port. Only the editor addressed by a returned session can receive that page. */
export class DocumentDesk {
  readonly #port: SessionPort;
  readonly #listeners = new Set<() => void>();
  readonly emptyEditor: Editor;
  #documents: ScoreDocument[] = [];
  #active: ScoreDocument | null = null;
  #focusScore = true;
  #activation = 0;
  #master = { volume: 100, muted: false };
  #opening: { readonly editor: Editor; readonly score: ScoreChoice; readonly focus: boolean } | null = null;
  #openingBusy = false;
  #close: ClosePlan | null = null;
  #closing = false;
  #checkingClose = false;
  #prompt: ScoreDocument | null = null;
  #error: string | { saveOwner: string; message: string } | null = null;
  #quit = false;
  #started = false;
  #state: DeskState;
  #windowBlock: WindowGuard | null = null;

  constructor(port: SessionPort) {
    this.#port = port;
    this.emptyEditor = new Editor(port);
    this.#state = this.#snapshot();
  }

  readonly #lifecycle: DocumentLifecycle = {
    activationOf: (source) => (this.#active?.editor === source ? this.#activation : undefined),
    opened: (source, score, page, displayName) => {
      const owner = this.#documents.find((document) => document.editor === source);
      if (!owner || page.score.session === owner.id) throw new Error("The new score reply came from another document.");
      this.#adopt(score, page, displayName ?? "Imported score", owner === this.#active);
    },
    existing: async (source, id, session) => {
      const owner = this.#documents.find((document) => document.editor === source);
      if (!owner) throw new Error("The project Open request no longer belongs to this window.");
      const found = this.#find(session);
      if (found) {
        if (found.editor.state()?.page.project?.id !== id) throw new Error("The library replied with another project.");
        if (owner === this.#active) this.#activate(found, true);
        return;
      }

      // An earlier Open can succeed in Rust with no reply in the window. Read that exact session.
      const page = await withinProjectWait(
        () => this.#port.read(session, openingPage()),
        `Open Project ${id} again to check the result.`,
      );
      if (page?.score?.session !== session || page.project?.id !== id)
        throw new Error(`The library replied with another score. Open Project ${id} again to check the result.`);
      this.#adopt("project", page, `Project ${id}`, owner === this.#active);
    },
  };

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  state = (): DeskState => this.#state;

  /** A refusal callback presents feedback in its owning view when an action is refused. */
  bindWindow(block: WindowGuard): () => void {
    this.#windowBlock = block;
    return () => {
      if (this.#windowBlock === block) this.#windowBlock = null;
    };
  }

  hasPendingWork = (): boolean =>
    this.#opening !== null ||
    this.#close !== null ||
    this.#documents.some(
      (document) =>
        dirty(document) || !!document.editor.documentCloseBlock() || document.editor.project().status !== "ready",
    );

  async start(): Promise<void> {
    if (this.#started) return;
    this.#started = true;
    await this.open();
  }

  async open(score: ScoreChoice = "guitar", focus = true): Promise<void> {
    if (!this.#canAct()) return;
    this.#active?.editor.stopPlayback();
    this.#opening = { score, focus, editor: new Editor(this.#port, undefined, this.#lifecycle) };
    await this.retryOpen();
  }

  async retryOpen(): Promise<void> {
    const intent = this.#opening;
    if (!intent || this.#openingBusy) return;
    this.#openingBusy = true;
    this.#error = null;
    this.#publish();
    try {
      await intent.editor.open(intent.score);
      if (intent.score === "bass4" && !confirmsBassOpening(intent.editor.state()?.page))
        throw new Error("The new score reply did not confirm a blank bass.");
      // A score dialog can open while the new score is loading. Keep its editor underneath it.
      const blocked = this.#changeBlock(false);
      this.#attach(
        intent.editor,
        SCORES.find(({ choice }) => choice === intent.score)?.tab ?? intent.score,
        !this.#active || !blocked,
        intent.focus,
      );
      this.#opening = null;
    } catch (error) {
      if (error instanceof CallError) {
        this.#error = error.message;
        this.#opening = null;
      } else {
        this.#error = "The Open result is unknown. Use Check Open result to retry the same request.";
      }
    } finally {
      this.#openingBusy = false;
      this.#publish();
    }
  }

  select(id: string, focus = true): boolean {
    const document = this.#find(id);
    if (!document) return false;
    if (document === this.#active) return true;
    if (!this.#canAct()) return false;
    this.#activate(document, focus);
    return true;
  }

  updateView(id: string, change: Partial<Pick<DocumentView, "size" | "fixedPage">>): void {
    if (this.#active?.id !== id) return;
    Object.assign(this.#active.view, change);
    this.#publish();
  }

  cycle(backward: boolean): void {
    if (!this.#active) return;
    const count = this.#documents.length;
    const index = this.#documents.indexOf(this.#active);
    const target = this.#documents[(index + (backward ? count - 1 : 1)) % count];
    if (target) this.select(target.id);
  }

  move(id: string, before: string | null): void {
    if (id === before || !this.#canAct()) return;
    const document = this.#find(id);
    const remaining = this.#documents.filter((entry) => entry !== document);
    const index = before === null ? remaining.length : remaining.findIndex((entry) => entry.id === before);
    if (!document || index < 0) return;
    remaining.splice(index, 0, document);
    this.#documents = remaining;
    this.#publish();
  }

  async save(id: string): Promise<void> {
    if (!this.#canAct()) return;
    const document = this.#find(id);
    if (!document) return;
    const saved = await document.editor.saveDocument();
    if (!saved && document !== this.#active) {
      this.#error = this.#saveFailure(document);
      this.#publish();
    } else if (saved && typeof this.#error === "object" && this.#error?.saveOwner === document.id) {
      this.#error = null;
      this.#publish();
    }
  }

  #saveFailure(document: ScoreDocument) {
    const error = document.editor.project().error;
    if (error && document === this.#active) return null;
    const title = titleOf(document);
    return {
      saveOwner: document.id,
      message: error ? `Could not save ${title}. ${error}` : `Could not save ${title}.`,
    };
  }

  async requestClose(id: string | null, quit = false): Promise<void> {
    const targets = id === null ? [...this.#documents] : this.#documents.filter((document) => document.id === id);
    if (targets.length === 0) return;
    // Do this before the window's native-close hook can cancel another tab's import.
    for (const document of targets) {
      const blocked = document.editor.documentBlock("close");
      if (blocked?.kind === "restore") {
        if (document === this.#active) document.editor.reportPendingRestore();
        else this.#refuse(`${titleOf(document)}. ${blocked.message}`);
        return;
      }
    }
    if (!this.#canAct(quit)) return;
    for (const document of targets) {
      const blocked = document.editor.documentBlock("close");
      if (blocked) {
        this.#activate(document, true, blocked.kind === "passage");
        if (blocked.kind === "passage") document.editor.reportPendingPassage();
        else this.#refuse(`${titleOf(document)}. ${blocked.message}`);
        return;
      }
    }
    this.#active?.editor.stopPlayback();
    this.#close = { targets, quit, choices: new Map(), next: 0, saved: false };
    await this.#nextDecision();
  }

  async decideClose(decision: Decision): Promise<void> {
    const plan = this.#close;
    const selected = this.#prompt;
    if (!plan || !selected || this.#closing) return;
    if (decision === "cancel") {
      this.#close = null;
      this.#prompt = null;
      this.#publish();
      return;
    }
    if ((decision === "leave") !== (selected.editor.project().status === "uncertain")) return;
    plan.choices.set(selected, decision);
    this.#prompt = null;
    await this.#nextDecision();
  }

  async retryClose(): Promise<void> {
    if (this.#checkingClose && !this.#closing) await this.#finishClose();
  }

  async #nextDecision(): Promise<void> {
    const plan = this.#close;
    if (!plan) return;
    for (const document of plan.targets) {
      if (plan.choices.has(document)) continue;
      if (dirty(document) || document.editor.project().status === "uncertain") {
        this.#prompt = document;
        this.#publish();
        return;
      }
      plan.choices.set(document, "clean");
    }
    await this.#finishClose();
  }

  async #finishClose(): Promise<void> {
    const plan = this.#close;
    if (!plan || this.#closing) return;
    this.#closing = true;
    this.#error = null;
    this.#publish();
    let document: ScoreDocument | undefined;
    try {
      if (!plan.saved) {
        for (const target of plan.targets) {
          if (plan.choices.get(target) !== "save") continue;
          if (!(await target.editor.saveDocument()) || dirty(target)) {
            this.#error = this.#saveFailure(target);
            this.#close = null;
            return;
          }
        }
        plan.saved = true;
      }
      for (; plan.next < plan.targets.length; plan.next += 1) {
        document = plan.targets[plan.next];
        if (!document) break;
        const choice = plan.choices.get(document);
        await document.editor.closeDocument(
          choice === "discard",
          plan.quit && this.#documents.length === 1,
          choice === "leave",
        );
        this.#remove(document);
      }
      this.#quit = plan.quit;
      this.#close = null;
      this.#checkingClose = false;
    } catch (error) {
      this.#error = messageOf(error);
      this.#checkingClose = document?.editor.closeResultUnknown ?? false;
      if (!this.#checkingClose) this.#close = null;
    } finally {
      this.#closing = false;
      this.#publish();
    }
    if (!this.#documents.length && !this.#quit && !this.#close) await this.open();
  }

  #attach(editor: Editor, defaultTitle: string, activate: boolean, focus = true): void {
    const id = editor.state()?.page.score.session;
    if (!id || this.#find(id)) throw new Error("The reply did not identify a fresh score document.");
    let previousTitle: string | undefined;
    let previousDirty: boolean | undefined;
    const document: ScoreDocument = {
      id,
      editor,
      defaultTitle,
      view: { size: NORMAL_SIZE, fixedPage: false, scroll: null },
      unsubscribe: editor.subscribe(() => {
        const label = titleOf(document);
        const changed = dirty(document);
        if (previousTitle === label && previousDirty === changed) return;
        previousTitle = label;
        previousDirty = changed;
        this.#publish();
      }),
    };
    this.#documents.push(document);
    if (activate) this.#activate(document, focus);
    else this.#publish();
  }

  #adopt(score: "project" | "imported", page: Page, defaultTitle: string, activate: boolean): void {
    const found = this.#find(page.score.session);
    if (found) {
      const current = found.editor.state();
      if (current?.score !== score || current.page.project?.id !== page.project?.id)
        throw new Error("The new score reply identifies another document.");
      if (activate) this.#activate(found, true);
      return;
    }
    const editor = new Editor(this.#port, undefined, this.#lifecycle);
    editor.attachDocumentPage(score, page);
    this.#attach(editor, defaultTitle, activate);
  }

  #activate(document: ScoreDocument, focus: boolean, preserveError = false): void {
    const old = this.#active;
    if (old === document) return;
    if (old) {
      old.editor.cancelBeatExtension();
      old.editor.stopPlayback();
      this.#master = old.editor.previewLevel();
    }
    document.editor.setPreviewVolume(this.#master.volume);
    if (document.editor.previewLevel().muted !== this.#master.muted) document.editor.togglePreviewMute();
    this.#active = document;
    this.#activation += 1;
    this.#focusScore = focus;
    if (!preserveError) this.#error = null;
    this.#publish();
  }

  #remove(document: ScoreDocument): void {
    document.editor.cancelBeatExtension();
    document.unsubscribe();
    const index = this.#documents.indexOf(document);
    this.#documents.splice(index, 1);
    if (document === this.#active) {
      const next = this.#documents[index] ?? this.#documents[index - 1];
      if (next) this.#activate(next, true);
      else {
        this.#master = document.editor.previewLevel();
        this.#active = null;
        this.#activation += 1;
      }
    }
    this.#publish();
  }

  #find(id: string): ScoreDocument | undefined {
    return this.#documents.find((document) => document.id === id);
  }

  #canAct(nativeClose = false): boolean {
    if (this.#quit || this.#close || this.#opening) return false;
    const blocked = this.#changeBlock(nativeClose);
    if (!blocked) return true;
    if (blocked.kind === "passage") this.#active?.editor.reportPendingPassage();
    else if (blocked.kind === "restore") this.#active?.editor.reportPendingRestore();
    else if (blocked.kind === "window") blocked.report();
    else this.#refuse(blocked.message);
    return false;
  }

  #changeBlock(nativeClose: boolean) {
    const active = this.#active?.editor.documentBlock("switch");
    if (active?.kind === "restore") return active;
    const blocked = this.#windowBlock?.(nativeClose);
    if (typeof blocked === "function") return { kind: "window", report: blocked } as const;
    return blocked ? ({ kind: "other", message: blocked } as const) : active;
  }

  #refuse(error: string): void {
    this.#error = error;
    this.#publish();
  }

  #snapshot(): DeskState {
    return {
      active: this.#active,
      focusScore: this.#focusScore,
      activation: this.#activation,
      items: this.#documents.map((document) => ({ id: document.id, title: titleOf(document), dirty: dirty(document) })),
      opening: this.#openingBusy,
      closing: this.#closing,
      checkingOpen: this.#opening !== null && !this.#openingBusy,
      checkingClose: this.#checkingClose,
      prompt: this.#prompt
        ? {
            id: this.#prompt.id,
            title: titleOf(this.#prompt),
            uncertain: this.#prompt.editor.project().status === "uncertain",
          }
        : null,
      error: typeof this.#error === "string" ? this.#error : (this.#error?.message ?? null),
    };
  }

  #publish(): void {
    this.#state = this.#snapshot();
    for (const listener of this.#listeners) listener();
  }
}
