import type { ScoreWindow } from "@too-loud/notation-adapter";
import type { BarPoint, Page, PageRequest, SessionPort } from "../session/protocol.ts";
import type { EditorState } from "./editor.ts";
import { repeatWindowsAgree, validRepeatTransitions, validRepeatWindow } from "./repeats.ts";

export const FOLLOW_WAIT_MS = 5000;

interface Demand {
  readonly id: number;
  readonly source: ScoreWindow;
  readonly previous: ScoreWindow | null;
  readonly request: PageRequest;
  readonly known: readonly BarPoint[];
}

export interface FollowPage {
  readonly id: number;
  readonly score: ScoreWindow | null;
}

interface FollowState {
  readonly owner: number;
  readonly enabled: boolean;
  readonly page: FollowPage | null;
  readonly message: string | null;
}

export function followFirst(score: ScoreWindow, bar: number, size: number): number | null {
  if (
    !Number.isSafeInteger(bar) ||
    bar < 1 ||
    bar > score.measureCount ||
    score.measures.some(({ number }) => number === bar)
  ) {
    return null;
  }
  return Math.min(1 + Math.floor((bar - 1) / size) * size, Math.max(1, score.measureCount - size + 1));
}

/** A read can see a newer revision. It has no authority to adopt it or any editing metadata. */
function projection({ score, staff, voice }: Page, { source, previous, request, known }: Demand): ScoreWindow | null {
  const part = source.parts.find(({ staves }) => staves.some((candidate) => candidate.staff === staff));
  if (
    score.session !== source.session ||
    score.revision !== source.revision ||
    score.measureCount !== source.measureCount ||
    staff !== request.staff ||
    voice !== request.voice ||
    score.measures.length !== Math.min(request.count, source.measureCount) ||
    !part
  ) {
    return null;
  }
  const names = new Set<string>();
  for (const [index, head] of score.measures.entries()) {
    if (
      head.number !== request.first + index ||
      typeof head.measure !== "string" ||
      !head.measure ||
      names.has(head.measure) ||
      known.some(
        ({ number, measure }) =>
          (number === head.number && measure !== head.measure) || (measure === head.measure && number !== head.number),
      )
    ) {
      return null;
    }
    names.add(head.measure);
  }
  if (
    !validRepeatWindow(score) ||
    !repeatWindowsAgree(source, score) ||
    (previous && !repeatWindowsAgree(previous, score))
  )
    return null;
  const matches = score.parts.filter(({ part: name }) => name === part.part);
  const own = matches[0];
  if (
    matches.length !== 1 ||
    !own ||
    own.staves.length !== part.staves.length ||
    own.instrument.kind !== part.instrument.kind ||
    own.staves.some(
      (candidate, index) =>
        candidate.staff !== part.staves[index]?.staff ||
        candidate.bars.length !== score.measures.length ||
        candidate.bars.some(
          (bar, index) =>
            bar.measure !== score.measures[index]?.measure ||
            (candidate.staff === staff && bar.voices.filter((entry) => entry.voice === voice).length !== 1),
        ),
    )
  ) {
    return null;
  }
  const staffOwners = score.parts.filter(({ staves }) => staves.some((candidate) => candidate.staff === staff));
  return staffOwners.length === 1 && validRepeatTransitions(score) ? { ...score, parts: [own] } : null;
}

/** One read at a time. While it runs, retain only the latest demand. */
export class PlaybackFollow {
  #state: FollowState | null = null;
  #demand: Demand | null = null;
  #next = 0;
  #reading = false;
  #timer: ReturnType<typeof setTimeout> | undefined;
  readonly #listeners = new Set<() => void>();

  constructor(
    private readonly port: Pick<SessionPort, "read">,
    private readonly size: number,
  ) {}

  snapshot = (): FollowState | null => this.#state;

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  update(
    owner: number | null,
    editor: Pick<EditorState, "page" | "step"> | null,
    bar: number | null,
    loop: readonly BarPoint[],
  ): void {
    if (owner === null || !editor) {
      this.#retire();
      this.#show(null);
      return;
    }
    const current = this.#state?.owner === owner ? this.#state : { owner, enabled: true, page: null, message: null };
    if (!current.enabled) return;
    const {
      page: { score, staff, voice },
      step,
    } = editor;
    const first = bar === null ? null : followFirst(score, bar, this.size);
    if (first === null || bar === null) {
      this.#retire();
      this.#show(current.page ? { ...current, page: null } : current);
      return;
    }
    const old = this.#demand;
    if (
      this.#state === current &&
      old?.source === score &&
      old.request.first === first &&
      old.request.staff === staff &&
      old.request.voice === voice &&
      old.request.step === step
    ) {
      return;
    }
    const previous = this.#state === current ? (current.page?.score ?? old?.previous) : null;
    this.#retire();
    const demand: Demand = {
      id: ++this.#next,
      source: score,
      previous: previous?.session === score.session && previous.revision === score.revision ? previous : null,
      known: [...score.measures, ...loop],
      request: { first, count: this.size, staff, voice, step, caret: { number: bar, onset: "first" } },
    };
    this.#demand = demand;
    this.#timer = setTimeout(() => this.fail(demand.id, "The playback page did not arrive."), FOLLOW_WAIT_MS);
    this.#show({ ...current, page: { id: demand.id, score: null } });
    this.#pump();
  }

  setEnabled(enabled: boolean): boolean {
    const current = this.#state;
    if (!current || (enabled && current.enabled)) return false;
    this.#retire();
    this.#show({ ...current, enabled, page: null, message: null });
    return true;
  }

  fail(id: number, message: string): void {
    const current = this.#state;
    if (current?.page?.id !== id) return;
    this.#retire();
    this.#show({ ...current, enabled: false, page: null, message });
  }

  #show(state: FollowState | null): void {
    if (this.#state === state) return;
    this.#state = state;
    for (const listener of this.#listeners) listener();
  }

  #retire(): void {
    clearTimeout(this.#timer);
    this.#demand = null;
  }

  #pump(): void {
    const demand = this.#demand;
    if (!demand || this.#reading || this.#state?.page?.score) return;
    this.#reading = true;
    void this.#read(demand);
  }

  async #read(demand: Demand): Promise<void> {
    try {
      const answer = await this.port.read(demand.source.session, demand.request);
      const current = this.#state;
      if (this.#demand !== demand || !current) return;
      const score = projection(answer, demand);
      if (!score) {
        this.fail(demand.id, "The playback page no longer matches the score.");
        return;
      }
      clearTimeout(this.#timer);
      this.#show({ ...current, page: { id: demand.id, score } });
    } catch {
      this.fail(demand.id, "The playback page could not be read.");
    } finally {
      this.#reading = false;
      this.#pump();
    }
  }
}
