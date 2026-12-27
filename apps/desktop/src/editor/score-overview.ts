import type { Name, ScoreWindow } from "@too-loud/notation-adapter";
import {
  type Overview,
  type OverviewCall,
  type OverviewChannel,
  type OverviewPart,
  type OverviewState,
  overviewWidth,
} from "../session/overview.ts";
import type { BarPoint, SessionPort } from "../session/protocol.ts";
import { barOverview } from "../workspace/overview.ts";
import { sectionLabelError } from "./section-label.ts";

export const OVERVIEW_WAIT_MS = 5000;

export async function requestOverview(port: Pick<SessionPort, "overview">, request: OverviewCall): Promise<Overview> {
  const abort = new AbortController();
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const answer = port.overview?.(request, abort.signal);
    if (!answer) throw new Error("Score overview is unavailable.");
    const deadline = new Promise<never>((_, reject) => {
      timer = setTimeout(() => {
        reject(new Error("No score overview came."));
        abort.abort();
      }, OVERVIEW_WAIT_MS);
    });
    return await Promise.race([answer, deadline]);
  } finally {
    clearTimeout(timer);
  }
}

const sameScore = (key: OverviewCall, score: ScoreWindow): boolean =>
  key.session === score.session && key.revision === score.revision;

const matchesPoint = (left: BarPoint | undefined, right: BarPoint): boolean =>
  !!left && left.measure === right.measure && left.number === right.number;

/** A summary and a score projection must agree wherever either knows a shared measure identity. */
export function overviewAgreesWithPage(data: Overview, score: ScoreWindow): boolean {
  if (
    data.session !== score.session ||
    data.revision !== score.revision ||
    data.measureCount !== score.measureCount ||
    data.parts.length !== score.parts.length ||
    !data.parts.every(({ part }, i) => part === score.parts[i]?.part)
  ) {
    return false;
  }
  const first = data.measures[0]?.number ?? 0;
  const last = first + data.measures.length - 1;
  const positions = new Map(data.measures.map(({ measure, number }) => [measure, number]));
  for (const point of score.measures) {
    const expected = positions.get(point.measure);
    if (expected !== undefined && expected !== point.number) return false;
    if (point.number >= first && point.number <= last) {
      const summary = data.measures[point.number - first];
      if (!matchesPoint(summary, point) || summary?.section !== point.section) return false;
    }
  }
  return barOverview(score).every(({ bars }, i) =>
    bars.every(({ number, pitches, percussion, rests }) => {
      if (number < first || number > last) return true;
      const summary = data.parts[i]?.bars[number - first];
      return summary?.pitches === pitches && summary.percussion === percussion && summary.rests === rests;
    }),
  );
}

/** The same single-line scalar policy as the project model, for untrusted overview replies. */
function isSection(value: unknown): value is string {
  return typeof value === "string" && sectionLabelError(value) === null;
}

const isCount = (value: number): boolean => Number.isSafeInteger(value) && value >= 0;

export function verifiedOverview(data: Overview, key: OverviewCall, score: ScoreWindow): Overview | null {
  const length = Math.min(key.count, score.measureCount - key.first + 1);
  if (
    !data ||
    !Array.isArray(data.measures) ||
    data.measures.length !== length ||
    !Array.isArray(data.parts) ||
    data.parts.length !== score.parts.length
  ) {
    return null;
  }
  const measures = new Set<Name>();
  for (const [i, point] of data.measures.entries()) {
    if (
      !point ||
      point.number !== key.first + i ||
      typeof point.measure !== "string" ||
      !point.measure ||
      ("section" in point && !isSection(point.section)) ||
      measures.has(point.measure)
    ) {
      return null;
    }
    measures.add(point.measure);
  }
  const parts = new Set<Name>();
  for (const row of data.parts) {
    if (
      !row ||
      typeof row.part !== "string" ||
      !row.part ||
      parts.has(row.part) ||
      !Array.isArray(row.bars) ||
      row.bars.length !== length
    ) {
      return null;
    }
    for (const bar of row.bars) {
      if (!bar || !isCount(bar.pitches) || !isCount(bar.percussion) || !isCount(bar.rests)) return null;
    }
    parts.add(row.part);
  }
  if (!overviewAgreesWithPage(data, score)) return null;

  // Keep the accepted evidence independent of the transport's objects.
  return Object.freeze({
    session: data.session,
    revision: data.revision,
    measureCount: data.measureCount,
    measures: Object.freeze(
      data.measures.map(({ number, measure, section }) =>
        Object.freeze(section === undefined ? { number, measure } : { number, measure, section }),
      ),
    ),
    parts: Object.freeze(
      data.parts.map(({ part, bars }: OverviewPart) =>
        Object.freeze({
          part,
          bars: Object.freeze(
            bars.map(({ pitches, percussion, rests }) => Object.freeze({ pitches, percussion, rests })),
          ),
        }),
      ),
    ),
  });
}

/** One active transport wait and one desired chunk. Replacing the demand revokes it immediately. */
export class ScoreOverview implements OverviewChannel {
  #state: OverviewState | null = null;
  #reading = false;
  readonly #listeners = new Set<() => void>();

  constructor(
    private readonly port: Pick<SessionPort, "overview">,
    private readonly live: () => ScoreWindow | null,
  ) {}

  snapshot = (): OverviewState | null => this.#state;

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  show = (score: ScoreWindow, first: number): void => {
    if (score !== this.live()) return;
    const count = overviewWidth(score.parts.length);
    if (
      score.measureCount <= score.measures.length ||
      !score.parts.length ||
      !count ||
      !Number.isSafeInteger(first) ||
      first < 1 ||
      first > score.measureCount ||
      (first - 1) % count !== 0
    ) {
      this.hide();
      return;
    }
    const previous = this.#state;
    if (previous && sameScore(previous, score) && previous.first === first && previous.count === count) return;
    const { session, revision } = score;
    this.#publish({ session, revision, first, count, status: "loading", data: null });
    this.#pump();
  };

  hide = (): void => this.#publish(null);

  retry = (): void => {
    const state = this.#state;
    const score = this.live();
    if (!score || state?.status !== "error" || !sameScore(state, score)) return;
    this.#publish({ ...state, status: "loading" });
    this.#pump();
  };

  /** A replacement can retire the data before the panel has observed the new page. */
  refresh(): void {
    const state = this.#state;
    if (!state) return;
    const score = this.live();
    if (!score || !sameScore(state, score)) this.hide();
    else if (state.data && !overviewAgreesWithPage(state.data, score)) {
      this.#publish({ ...state, status: "error", data: null });
    }
  }

  /** The result is a receipt whose identity can be checked again after the page read. */
  target(score: ScoreWindow, staff: Name, point: BarPoint): Overview | null {
    const state = this.#state;
    if (
      score !== this.live() ||
      !state?.data ||
      !sameScore(state, score) ||
      !Number.isSafeInteger(point.number) ||
      !matchesPoint(state.data.measures[point.number - state.first], point)
    ) {
      return null;
    }
    const part = score.parts.findIndex(({ staves }) => staves.some((candidate) => candidate.staff === staff));
    return part >= 0 && state.data.parts[part]?.part === score.parts[part]?.part ? state.data : null;
  }

  #publish(state: OverviewState | null): void {
    if (state === this.#state) return;
    this.#state = state;
    for (const listener of this.#listeners) listener();
  }

  #pump(): void {
    const wanted = this.#state;
    if (!this.#reading && wanted?.status === "loading") {
      this.#reading = true;
      void this.#read(wanted);
    }
  }

  async #read(wanted: OverviewState): Promise<void> {
    try {
      const { session, revision, first, count } = wanted;
      const reply = await requestOverview(this.port, { session, revision, first, count });
      const score = this.live();
      if (this.#state !== wanted || !score || !sameScore(wanted, score)) return;
      const data = verifiedOverview(reply, wanted, score);
      this.#publish({ ...wanted, status: data ? "ready" : "error", data });
    } catch {
      if (this.#state === wanted) this.#publish({ ...wanted, status: "error", data: null });
    } finally {
      this.#reading = false;
      this.#pump();
    }
  }
}
