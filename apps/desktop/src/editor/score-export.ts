import type { ProjectStatus, SessionPort } from "../session/protocol.ts";
import {
  checkedScoreExportResult,
  type ScoreExportAction,
  type ScoreExportCall,
  type ScoreExportFolder,
  type ScoreExportFormat,
  type ScoreExportIdentity,
  type ScoreExportIssue,
  type ScoreExportReview,
  type ScoreExportScope,
  validScoreExportStem,
} from "../session/score-export.ts";

export interface ScoreExportBasis {
  readonly session: string;
  readonly revision: string;
  readonly folder: ScoreExportFolder;
}

type Unresolved = "review" | "write" | "cancel";
type Phase =
  "input" | "reviewing" | "ready" | "writing" | "checking" | "cancelling" | "unresolved" | "complete" | "failure";

export interface ScoreExportState {
  readonly basis: ScoreExportBasis;
  readonly phase: Phase;
  readonly request?: ScoreExportIdentity;
  readonly review?: ScoreExportReview;
  readonly message?: string;
  readonly issues?: readonly ScoreExportIssue[];
  readonly unresolved?: Unresolved;
  readonly canLeave?: boolean;
}

export interface ScoreExportOwner extends Omit<ScoreExportScope, "folder"> {
  readonly session: string;
  readonly revision: string;
  readonly activation: number | null;
  readonly project: ProjectStatus | null;
}

const active = new WeakMap<SessionPort, ScoreExportDraft>();
const abandoned = new WeakSet<SessionPort>();
const dialogBlock = "Finish the open score export first.";
const retired = "The score or its project changed. Close this dialog and review the current score.";
const noAnswer = "The export review is unconfirmed. Check its result or cancel the review.";
const uncertainWrite = "The file may already have been written. Check the result for this export.";
const uncertainCancel = "Cancellation is unconfirmed. Check the result or resolve this export before starting another.";

function sameOwner(left: ScoreExportOwner, right: ScoreExportOwner | null): boolean {
  return (
    !!right &&
    left.session === right.session &&
    left.revision === right.revision &&
    left.activation === right.activation &&
    left.project?.id === right.project?.id &&
    left.project?.dirty === right.project?.dirty &&
    left.parts === right.parts &&
    left.writtenBars === right.writtenBars &&
    left.repeats === right.repeats
  );
}

/** Owns the dialog and a single named request. Rust owns the score, bytes and write. */
export class ScoreExportDraft {
  #state: ScoreExportState | null = null;
  #owner: ScoreExportOwner | null = null;

  constructor(
    private readonly port: SessionPort,
    private readonly owner: () => ScoreExportOwner | null,
    private readonly available: () => string | null,
    private readonly notify: () => void,
    private readonly operation: () => string,
    private readonly deliver: (call: ScoreExportCall) => Promise<unknown>,
  ) {}

  state = (): ScoreExportState | null => this.#state;

  block(): string | null {
    if (!this.port.scoreExport || !this.port.scoreExportFolder) return "Score export is unavailable in this window.";
    if (active.has(this.port)) return dialogBlock;
    if (abandoned.has(this.port))
      return "An export result was left unconfirmed. Start a new app session before exporting again.";
    return this.available();
  }

  begin(): ScoreExportBasis | null {
    const folder = this.port.scoreExportFolder;
    const owner = this.owner();
    if (!folder || !owner || this.block()) return null;
    const { session, revision } = owner;
    const basis = Object.freeze({ session, revision, folder });
    this.#owner = owner;
    active.set(this.port, this);
    this.#show({ basis, phase: "input" });
    return basis;
  }

  finish(basis: ScoreExportBasis): boolean {
    const current = this.#state;
    if (current?.basis !== basis || (current.phase !== "complete" && current.phase !== "failure")) return false;
    this.#close();
    return true;
  }

  leave(basis: ScoreExportBasis): boolean {
    const current = this.#state;
    if (current?.basis !== basis || current.phase !== "unresolved" || !current.canLeave) return false;
    abandoned.add(this.port);
    this.#close();
    return true;
  }

  async review(basis: ScoreExportBasis, format: ScoreExportFormat, stem: string): Promise<void> {
    const current = this.#state;
    if (current?.basis !== basis || (current.phase !== "input" && current.phase !== "failure")) return;
    if (!this.#isCurrent()) return this.#show({ basis, phase: "failure", message: retired });
    const blocked = this.available();
    if (blocked) return this.#show({ basis, phase: "failure", message: blocked });
    if ((format !== "midi" && format !== "musicXml") || !validScoreExportStem(stem))
      return this.#show({ basis, phase: "failure", message: "Choose an export format and a valid file name." });
    const { session, revision } = basis;
    const request = Object.freeze({ session, revision, operation: this.operation(), format, stem });
    await this.#send({ basis, request, phase: "reviewing" }, { do: "review" }, "review");
  }

  async approve(basis: ScoreExportBasis): Promise<void> {
    const current = this.#state;
    if (current?.basis !== basis || current.phase !== "ready" || !current.request || !current.review) return;
    if (!this.#isCurrent() || this.available()) {
      // Retire this exact pending approval even if the scope has already moved on.
      return this.#send({ ...current, phase: "cancelling" }, { do: "cancel" }, "cancel");
    }
    await this.#send({ ...current, phase: "writing" }, { do: "write", review: current.review }, "write");
  }

  async cancel(basis: ScoreExportBasis): Promise<void> {
    const current = this.#state;
    if (current?.basis !== basis) return;
    if (current.phase === "input" || current.phase === "failure" || current.phase === "complete") return this.#close();
    if (
      current.phase !== "reviewing" &&
      current.phase !== "ready" &&
      !(current.phase === "unresolved" && current.unresolved === "review")
    )
      return;
    await this.#send({ ...current, phase: "cancelling" }, { do: "cancel" }, "cancel");
  }

  async check(basis: ScoreExportBasis): Promise<void> {
    const current = this.#state;
    if (current?.basis !== basis || current.phase !== "unresolved" || !current.unresolved) return;
    await this.#send({ ...current, phase: "checking" }, { do: "check" }, current.unresolved);
  }

  async resolve(basis: ScoreExportBasis): Promise<void> {
    const current = this.#state;
    if (
      current?.basis !== basis ||
      current.phase !== "unresolved" ||
      (current.unresolved !== "write" && current.unresolved !== "cancel")
    )
      return;
    await this.#send({ ...current, phase: "cancelling" }, { do: "cancel" }, current.unresolved);
  }

  #isCurrent(): boolean {
    return (
      this.#state?.basis.folder === this.port.scoreExportFolder &&
      this.#owner !== null &&
      sameOwner(this.#owner, this.owner())
    );
  }

  async #send(state: ScoreExportState, action: ScoreExportAction, purpose: Unresolved): Promise<void> {
    const { basis, request, review } = state;
    const owner = this.#owner;
    if (!request || !owner) return;
    const scope: ScoreExportScope = { ...owner, folder: basis.folder };
    const call = Object.freeze({ ...request, action: Object.freeze(action) });
    const wasUnresolved = this.#state?.phase === "unresolved";
    this.#show(state);
    if (state !== this.#state) return; // A synchronous Cancel or a retired dialog superseded this dispatch.
    if ((action.do === "review" || action.do === "write") && !this.#isCurrent()) {
      if (action.do === "review") this.#show({ basis, phase: "failure", message: retired });
      else await this.#send({ ...state, phase: "cancelling" }, { do: "cancel" }, "cancel");
      return;
    }

    const raw = await this.deliver(call).catch(() => null);
    if (state !== this.#state) return;
    if (!this.#isCurrent() && purpose === "review") {
      await this.#send({ ...state, phase: "cancelling" }, { do: "cancel" }, "cancel");
      return;
    }
    const result = checkedScoreExportResult(raw, request, scope, purpose === "write" ? review : undefined);
    const unresolved = (message: string, canLeave: boolean) =>
      this.#show({
        basis,
        request,
        ...(review && { review }),
        phase: "unresolved",
        unresolved: purpose,
        message,
        canLeave,
      });

    if (result?.kind === "ready") {
      if (purpose === "review") {
        this.#show({ basis, request, phase: "ready", review: result.review });
      } else {
        unresolved(purpose === "write" ? uncertainWrite : uncertainCancel, state.canLeave === true);
      }
    } else if (result?.kind === "written") {
      // Admission already happened. This is the exact receipt for that earlier scope.
      this.#show({ basis, request, phase: "complete", review: result.review });
    } else if (result?.kind === "cancelled") {
      if (purpose === "write")
        this.#show({
          basis,
          request,
          phase: "failure",
          message: "This export was cancelled before a file was written.",
        });
      else this.#close();
    } else if (result?.kind === "unknown") {
      unresolved(
        purpose === "write"
          ? `${result.message} Check the destination manually if you leave.`
          : purpose === "cancel"
            ? uncertainCancel
            : noAnswer,
        true,
      );
    } else if (result && !(result.kind === "unavailable" && purpose === "cancel")) {
      this.#show({
        basis,
        request,
        phase: "failure",
        message: result.message,
        ...(result.kind === "blocked" && { issues: result.issues }),
      });
    } else {
      const message = purpose === "write" ? uncertainWrite : purpose === "cancel" ? uncertainCancel : noAnswer;
      unresolved(message, wasUnresolved || state.canLeave === true);
    }
  }

  #show(state: ScoreExportState): void {
    this.#state = Object.freeze(state);
    this.notify();
  }

  #close(): void {
    this.#state = null;
    this.#owner = null;
    if (active.get(this.port) === this) active.delete(this.port);
    this.notify();
  }
}
