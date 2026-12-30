import type { PreviewBar, PreviewBarContext, PreviewHold } from "./player.ts";

export const PREVIEW_SPEEDS = [25, 50, 60, 70, 80, 90, 100] as const;
export type PreviewSpeed = (typeof PREVIEW_SPEEDS)[number];
export const DEFAULT_PREVIEW_SPEED = 100;
export const MAX_BAR_RANGE = 64;
export type PreviewLoop = boolean | { readonly throughBar: number };
export type PreviewClick = "countIn" | "metronome" | "both";

export interface PracticeScope {
  readonly percent: PreviewSpeed;
  readonly startBar: number;
  readonly throughBar: number | null;
  readonly click?: PreviewClick;
}

/** Practice pulses in one supported full bar. */
export type BeatCount = 2 | 3 | 4;
type BeatRow =
  readonly [number, number] | readonly [number, number, number] | readonly [number, number, number, number];
type Tokens = readonly (readonly number[])[];
type HoldTokens = readonly [start: number, end: number];

interface PhasePayload {
  readonly whole: number;
  readonly increment: number;
  readonly denominator: number;
  readonly bars: readonly number[];
  readonly holds: readonly HoldTokens[];
  readonly context?: Tokens;
  readonly cursor?: Tokens;
  readonly beats?: readonly BeatRow[];
}

export type PracticeReceipt = PracticeScope & {
  readonly first: number;
  readonly last: number;
  readonly peak: number;
  readonly beats?: readonly BeatRow[];
  /** The width of each beat row. Rust sends it if any row has fewer than four beats. */
  readonly beatCounts?: readonly BeatCount[];
} & (
    | { readonly mode: "integral" | "compatibility"; readonly phase?: never }
    | { readonly mode: "fractional"; readonly phase: PhasePayload }
  );

/** Checks whether a validated written meter can describe this count row. */
export function practiceCountMeter(meter: PreviewBarContext["meter"] | undefined, width: BeatCount) {
  if (!meter) return undefined;
  if (meter.unit === 4 && meter.beats === width) return meter;
  if (meter.unit === 8 && meter.beats === width * 3) return meter;
  return undefined;
}

export function isPreviewSpeed(value: number): value is PreviewSpeed {
  return PREVIEW_SPEEDS.some((speed) => speed === value);
}

export function previewScope(
  startBar: number,
  loop: PreviewLoop,
  percent: PreviewSpeed,
  click?: PreviewClick,
): PracticeScope | undefined {
  if (!isPreviewSpeed(percent) || !integer(startBar, 1, 65_536)) throw invalidPractice();
  if (click !== undefined && click !== "countIn" && click !== "metronome" && click !== "both") throw invalidPractice();
  const options = click === undefined ? { percent, startBar } : { percent, startBar, click };
  if (loop === false) {
    return percent === DEFAULT_PREVIEW_SPEED && click === undefined
      ? undefined
      : Object.freeze({ ...options, throughBar: null });
  }
  const throughBar = typeof loop === "object" ? loop.throughBar : startBar;
  if (!integer(throughBar, startBar, Math.min(65_536, startBar + MAX_BAR_RANGE - 1))) {
    throw new Error(`Select between 1 and ${MAX_BAR_RANGE} bars to loop.`);
  }
  return Object.freeze({ ...options, throughBar });
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function hasClickFields(value: object): boolean {
  return Object.hasOwn(value, "click") || Object.hasOwn(value, "beats") || Object.hasOwn(value, "beatCounts");
}

export function integer(value: unknown, min: number, max: number): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= min && value <= max;
}

export function gcd(left: bigint, right: bigint): bigint {
  while (right !== 0n) [left, right] = [right, left % right];
  return left;
}

export function effectiveTempo(authored: string, percent: PreviewSpeed): string {
  if (percent === DEFAULT_PREVIEW_SPEED) return authored;
  const [whole = "0", fraction = "1"] = authored.split("/");
  const numerator = BigInt(whole) * BigInt(percent);
  const denominator = BigInt(fraction) * 100n;
  const by = gcd(numerator, denominator);
  return denominator === by ? String(numerator / by) : `${numerator / by}/${denominator / by}`;
}

export function invalidPractice(): Error {
  return new Error("MIDI preview returned invalid practice timing.");
}

const MAX_DENOMINATOR = 2 ** 53 - 2;
const MAX_VOICES = 64;

interface PhaseEdge {
  readonly frame: number;
  readonly token: number;
}

export interface ScheduledHold extends PreviewHold {
  /** Position in the complete, validated wire hold sequence. */
  readonly index: number;
  readonly startToken: number;
  readonly endToken: number;
  /** Signed output frame relative to the selected bar, before the attack was clipped. */
  readonly originalAttack?: PhaseEdge;
  /** Pass-local end before a bend was clipped at the right boundary. */
  readonly originalEnd?: PhaseEdge;
}

function compare(left: PhaseEdge, right: PhaseEdge): number {
  return left.frame - right.frame || left.token - right.token;
}

/** Smallest interval reached as the reduced period visits all residues. */
function minimumWidth(from: PhaseEdge, to: PhaseEdge): number {
  return to.frame - from.frame - Number(to.token < from.token);
}

function tokenRow(value: unknown, length: number, denominator: number): value is readonly number[] {
  if (!Array.isArray(value) || value.length !== length) return false;
  for (const token of value) {
    if (!integer(token, 0, denominator - 1)) return false;
  }
  return true;
}

function phasePayload(value: unknown, barCount: number, holdCount: number): Omit<PhasePayload, "context" | "cursor"> {
  if (
    !isRecord(value) ||
    !integer(value.whole, 2, Number.MAX_SAFE_INTEGER) ||
    !integer(value.denominator, 2, MAX_DENOMINATOR) ||
    !integer(value.increment, 1, value.denominator - 1) ||
    gcd(BigInt(value.increment), BigInt(value.denominator)) !== 1n ||
    !tokenRow(value.bars, barCount, value.denominator) ||
    !Array.isArray(value.holds) ||
    value.holds.length !== holdCount
  ) {
    throw invalidPractice();
  }
  const { whole, increment, denominator, bars } = value;
  const holds: HoldTokens[] = [];
  for (const pair of value.holds) {
    if (!Array.isArray(pair) || pair.length !== 2) throw invalidPractice();
    const [start, end] = pair;
    if (!integer(start, 0, denominator - 1) || !integer(end, 0, denominator - 1)) throw invalidPractice();
    holds.push([start, end]);
  }
  return { whole, increment, denominator, bars: bars.slice(), holds };
}

/** Absent counts mean four beats in every row. A list of the wrong length is refused unread. */
function offeredCounts(received: Record<string, unknown>, rowCount: number): readonly BeatCount[] | undefined {
  if (!Object.hasOwn(received, "beatCounts")) return undefined;
  const offered = received.beatCounts;
  if (!Array.isArray(offered) || offered.length !== rowCount) throw invalidPractice();
  const counts: BeatCount[] = [];
  for (let index = 0; index < rowCount; index += 1) {
    if (!Object.hasOwn(offered, index)) throw invalidPractice();
    const count: unknown = offered[index];
    if (count !== 2 && count !== 3 && count !== 4) throw invalidPractice();
    counts.push(count);
  }
  if (counts.every((count) => count === 4)) throw invalidPractice();
  return counts;
}

export function verifiedPractice(
  scope: PracticeScope | undefined,
  received: unknown,
  first: number,
  last: number,
  fullPeak: number,
  fullHolds: readonly PreviewHold[],
) {
  if (
    !scope ||
    !isRecord(received) ||
    "harmonic" in received ||
    received.percent !== scope.percent ||
    received.startBar !== scope.startBar ||
    received.throughBar !== scope.throughBar ||
    received.first !== first ||
    received.last !== last ||
    !integer(received.peak, fullPeak, MAX_VOICES) ||
    (scope.click === undefined
      ? hasClickFields(received)
      : !Object.hasOwn(received, "click") || received.click !== scope.click || !Object.hasOwn(received, "beats"))
  ) {
    throw invalidPractice();
  }

  const { mode, peak, phase, beats } = received;
  const running = scope.click === "metronome" || scope.click === "both";
  const beatCounts = offeredCounts(received, running ? last - first + 1 : 1);
  if (running && peak === MAX_VOICES) {
    throw new Error("The metronome needs one voice. This score already uses the 64-voice preview limit.");
  }
  switch (mode) {
    case "fractional":
      if (
        scope.throughBar === null ||
        !isRecord(phase) ||
        "harmonic" in phase ||
        Object.hasOwn(phase, "click") ||
        Object.hasOwn(phase, "beatCounts") ||
        Object.hasOwn(phase, "beats") !== running
      ) {
        throw invalidPractice();
      }
      return { mode, peak, phase, beats, beatCounts } as const;
    case "compatibility":
      // Expressive holds need exact recurring edges even if they are outside the current selection.
      if (
        scope.throughBar === null ||
        scope.percent !== DEFAULT_PREVIEW_SPEED ||
        fullHolds.some(
          (hold) =>
            hold.harmonic === true ||
            hold.bend !== undefined ||
            hold.vibrato !== undefined ||
            hold.tremoloBarVibrato !== undefined ||
            hold.transition !== undefined,
        )
      ) {
        throw invalidPractice();
      }
      if (running) throw new Error("The metronome is unavailable for this loop timing.");
      break;
    case "integral":
      break;
    default:
      throw invalidPractice();
  }
  if (Object.hasOwn(received, "phase") || peak !== fullPeak) throw invalidPractice();
  return { mode, peak, beats, beatCounts } as const;
}

export interface ClickTick {
  readonly start: number;
  readonly end: number;
  readonly token: number;
  readonly endToken: number;
  readonly accent: boolean;
}

export interface PracticeClicks {
  readonly count: readonly ClickTick[];
  /** Beats in the first selected bar, which alone supplies the count-in. */
  readonly countTotal: BeatCount;
  readonly running: readonly ClickTick[];
}

export function checkedClicks(
  click: PreviewClick,
  beats: unknown,
  beatCounts: readonly BeatCount[] | undefined,
  bars: readonly PreviewBar[],
  phaseBeats: unknown,
  phase?: { readonly tokens: readonly number[]; readonly denominator: number },
): PracticeClicks {
  const from = bars[0]?.start;
  const running = click !== "countIn";
  const rowCount = running ? bars.length : 1;
  const phaseRows: readonly unknown[] | undefined = Array.isArray(phaseBeats) ? phaseBeats : undefined;
  if (from === undefined || !Array.isArray(beats) || beats.length !== rowCount) throw invalidPractice();
  if (beatCounts && beatCounts.length !== rowCount) throw invalidPractice();
  if (phase && phaseRows?.length !== rowCount) throw invalidPractice();
  const countTotal = beatCounts?.[0] ?? 4;
  const ticks: ClickTick[] = [];
  for (let index = 0; index < rowCount; index += 1) {
    const bar = bars[index];
    const row: unknown = beats[index];
    const count = beatCounts?.[index] ?? 4;
    const offeredTokens = phaseRows?.[index];
    if (!bar || !Array.isArray(row) || row.length !== count || row[0] !== bar.start) throw invalidPractice();
    let tokens: readonly number[] | undefined;
    if (phase) {
      if (!tokenRow(offeredTokens, count, phase.denominator) || offeredTokens[0] !== phase.tokens[index]) {
        throw invalidPractice();
      }
      tokens = offeredTokens;
    }
    const endToken = phase?.tokens[index + 1] ?? 0;
    for (let beat = 0; beat < count; beat += 1) {
      const last = beat === count - 1;
      const start: unknown = row[beat];
      const end: unknown = last ? bar.end : row[beat + 1];
      if (!integer(start, bar.start, bar.end - 2) || !integer(end, start + 2, bar.end)) throw invalidPractice();
      const token = tokens?.[beat] ?? 0;
      const nextToken = last ? endToken : (tokens?.[beat + 1] ?? 0);
      if (minimumWidth({ frame: start, token }, { frame: end, token: nextToken }) < 2) throw invalidPractice();
      ticks.push({ start: start - from, end: end - from, token, endToken: nextToken, accent: beat === 0 });
    }
  }
  return {
    count: click === "metronome" ? [] : ticks.slice(0, countTotal),
    countTotal,
    running: running ? ticks : [],
  };
}

export function checkedPhase(
  phase: Record<string, unknown>,
  bars: readonly PreviewBar[],
  holds: readonly PreviewHold[],
  peak: number,
  deadFrames: number,
) {
  const {
    whole,
    increment,
    denominator,
    bars: tokens,
    holds: holdTokens,
  } = phasePayload(phase, bars.length + 1, holds.length);
  const firstFrame = bars[0]?.start;
  const lastFrame = bars.at(-1)?.end;
  const firstToken = tokens[0];
  const lastToken = tokens.at(-1);
  if (firstFrame === undefined || lastFrame === undefined || firstToken === undefined || lastToken === undefined) {
    throw invalidPractice();
  }
  const first = { frame: firstFrame, token: firstToken };
  const last = { frame: lastFrame, token: lastToken };
  const seam = BigInt(firstToken) + BigInt(increment);
  const divisor = BigInt(denominator);
  if (BigInt(lastToken) !== seam % divisor || BigInt(lastFrame - firstFrame) !== BigInt(whole) + seam / divisor) {
    throw invalidPractice();
  }
  let boundary = first;
  for (const [index, bar] of bars.entries()) {
    const token = tokens[index + 1];
    if (token === undefined) throw invalidPractice();
    const next = { frame: bar.end, token };
    if (minimumWidth(boundary, next) < 1) throw invalidPractice();
    boundary = next;
  }

  // Compare real tokens even at the range edges. Zero pairs for holds
  // strictly outside the rounded range are placeholders.
  const hasTokens = (hold: PreviewHold) => hold.end >= first.frame && hold.start <= last.frame;
  const selected: ScheduledHold[] = [];
  let previous = first;
  for (const [index, hold] of holds.entries()) {
    const pair = holdTokens[index];
    if (!pair) throw invalidPractice();
    const [startToken, endToken] = pair;
    if (!hasTokens(hold)) {
      if (startToken !== 0 || endToken !== 0) throw invalidPractice();
      continue;
    }
    if (hold.transition) {
      const target = holds[hold.transition.to];
      if (!target || (hasTokens(target) && endToken !== holdTokens[hold.transition.to]?.[0])) throw invalidPractice();
    }
    const start = { frame: hold.start, token: startToken };
    const end = { frame: hold.end, token: endToken };
    if (
      compare(start, end) >= 0 ||
      (hold.dead === true && compare(end, { frame: start.frame + deadFrames, token: start.token }) > 0)
    ) {
      throw invalidPractice();
    }
    const clippedStart = compare(start, first) < 0 ? first : start;
    const clippedEnd = compare(end, last) > 0 ? last : end;
    if (compare(clippedStart, clippedEnd) >= 0) continue;
    if (compare(previous, clippedStart) > 0 || minimumWidth(clippedStart, clippedEnd) < 2) throw invalidPractice();
    previous = clippedStart;
    selected.push({
      ...hold,
      index,
      start: clippedStart.frame - first.frame,
      end: clippedEnd.frame - first.frame,
      startToken: clippedStart.token,
      endToken: clippedEnd.token,
      ...(clippedStart !== start && (hold.bend || hold.vibrato || hold.tremoloBarVibrato)
        ? { originalAttack: { frame: start.frame - first.frame, token: start.token } }
        : {}),
      ...(clippedEnd !== end && hold.bend ? { originalEnd: { frame: end.frame - first.frame, token: end.token } } : {}),
    });
  }

  // The compressed tokens give a lower bound. Only the producer sees the
  // original exact ticks and can approve a higher normalization peak.
  const ends = selected.map((hold) => ({ frame: hold.end, token: hold.endToken })).sort(compare);
  let released = 0;
  for (const [index, hold] of selected.entries()) {
    const attack = { frame: hold.start, token: hold.startToken };
    let end = ends[released];
    while (end && compare(end, attack) <= 0) {
      released += 1;
      end = ends[released];
    }
    if (index + 1 - released > peak) throw invalidPractice();
  }
  if (selected.length === 0) throw invalidPractice();
  return { whole, increment, denominator, tokens, holds: selected, firstToken: first.token };
}

/** A collision on any reachable phase suppresses this projection alone. */
export function optionalTokens<T>(
  offered: unknown,
  base: readonly T[] | undefined,
  bars: readonly PreviewBar[],
  barTokens: readonly number[],
  denominator: number,
  groupFrames: (group: T) => readonly number[],
  includesEnd: boolean,
): Tokens | undefined {
  if (!base || !Array.isArray(offered) || offered.length !== bars.length) return undefined;
  const checked: (readonly number[])[] = [];
  for (const [index, group] of base.entries()) {
    const frames = groupFrames(group);
    const row: unknown = offered[index];
    const endToken = barTokens[index + 1];
    const endFrame = bars[index]?.end;
    if (
      endFrame === undefined ||
      endToken === undefined ||
      !tokenRow(row, frames.length, denominator) ||
      row[0] !== barTokens[index] ||
      (includesEnd && row.at(-1) !== endToken)
    ) {
      return undefined;
    }
    let previous: PhaseEdge | undefined;
    for (const [column, frame] of frames.entries()) {
      const token = row[column];
      if (token === undefined) return undefined;
      const current = { frame, token };
      if (previous && minimumWidth(previous, current) < 1) return undefined;
      previous = current;
    }
    if (!previous || (!includesEnd && minimumWidth(previous, { frame: endFrame, token: endToken }) < 1))
      return undefined;
    checked.push(row.slice());
  }
  return checked;
}
