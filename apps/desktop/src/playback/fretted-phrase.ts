import { isTransitionKind, type TransitionKind } from "@too-loud/notation-adapter";
import type { PreviewHold } from "./player.ts";
import { integer, isRecord, type ScheduledHold } from "./practice.ts";

export interface PreviewTransition {
  readonly kind: TransitionKind;
  readonly to: number;
}

function invalidTransition(): Error {
  return new Error("MIDI preview returned an invalid fretted transition.");
}

function ownValue(field: PropertyDescriptor | undefined): unknown {
  if (!field || !Object.hasOwn(field, "value")) throw invalidTransition();
  return field.value;
}

export function readTransition(hold: object, lastIndex: number): PreviewTransition | undefined {
  if ("transitionTo" in hold || "transitionFrom" in hold || "transition_to" in hold) throw invalidTransition();
  const field = Object.getOwnPropertyDescriptor(hold, "transition");
  if (!field && !("transition" in hold)) return undefined;
  const value = ownValue(field);
  if (!isRecord(value) || Reflect.ownKeys(value).length !== 2) throw invalidTransition();
  const kind = ownValue(Object.getOwnPropertyDescriptor(value, "kind"));
  const to = ownValue(Object.getOwnPropertyDescriptor(value, "to"));
  if (!isTransitionKind(kind) || !integer(to, 0, lastIndex)) throw invalidTransition();
  return { kind, to };
}

function hasExclusiveExpression(hold: PreviewHold): boolean {
  return (
    hold.dead === true ||
    hold.harmonic === true ||
    hold.vibrato !== undefined ||
    hold.tremoloBarVibrato !== undefined ||
    hold.bend !== undefined
  );
}

export function validateTransitions(holds: readonly PreviewHold[]): void {
  const incoming = new Set<number>();
  for (const [index, source] of holds.entries()) {
    const edge = source.transition;
    if (!edge) continue;
    const { kind, to } = edge;
    const destination = holds[to];
    if (
      to <= index ||
      incoming.has(to) ||
      !destination ||
      source.end !== destination.start ||
      source.part !== destination.part ||
      source.key === destination.key ||
      (kind === "hammerOn" && source.key > destination.key) ||
      (kind === "pullOff" && source.key < destination.key) ||
      hasExclusiveExpression(source) ||
      hasExclusiveExpression(destination)
    ) {
      throw invalidTransition();
    }
    incoming.add(to);
  }
}

interface PhraseSegment {
  readonly hold: ScheduledHold;
  readonly glideTo?: number;
}

export interface ScheduledAttack extends ScheduledHold {
  readonly phrase?: readonly PhraseSegment[];
}

/** Reuse the full hold identities after clipping. Each selected segment is visited once. */
export function phraseAttacks(holds: readonly ScheduledHold[]): readonly ScheduledAttack[] {
  if (!holds.some((hold) => hold.transition)) return holds;
  const byIndex = new Map(holds.map((hold) => [hold.index, hold]));
  const continuing = new Set<number>();
  for (const { transition } of holds) {
    if (transition && transition.kind !== "shiftSlide" && byIndex.has(transition.to)) continuing.add(transition.to);
  }
  const attacks: ScheduledAttack[] = [];
  for (const first of holds) {
    if (continuing.has(first.index)) continue;
    if (!first.transition || !byIndex.has(first.transition.to)) {
      attacks.push(first);
      continue;
    }
    const phrase: PhraseSegment[] = [];
    for (let hold: ScheduledHold | undefined = first; hold; ) {
      const edge: PreviewTransition | undefined = hold.transition;
      const target: ScheduledHold | undefined = edge && byIndex.get(edge.to);
      const slide = edge?.kind === "shiftSlide" || edge?.kind === "legatoSlide";
      phrase.push({ hold, ...(target && slide ? { glideTo: target.key } : {}) });
      hold = edge?.kind === "shiftSlide" ? undefined : target;
    }
    attacks.push({ ...first, phrase });
  }
  return attacks;
}

export function envelopeTimes(length: number) {
  const attack = Math.min(0.003, length / 4);
  const release = Math.min(0.018, length / 4);
  const decay = Math.min(0.075, (length - attack - release) / 2);
  return { attack, decay, release };
}

/** A Shift slide ends this envelope; every other join continues its carrier. */
export function automatePhrase(
  detune: AudioParam,
  gain: AudioParam,
  phrase: readonly PhraseSegment[],
  firstKey: number,
  rate: number,
  outputFrame: (frame: number, token: number) => number,
): void {
  let prior: PhraseSegment | undefined;
  let priorSustain = 0;
  for (const [index, segment] of phrase.entries()) {
    const { hold, glideTo } = segment;
    const startFrame = outputFrame(hold.start, hold.startToken);
    const endFrame = outputFrame(hold.end, hold.endToken);
    const start = startFrame / rate;
    const end = endFrame / rate;
    const length = (endFrame - startFrame) / rate;
    const peak = hold.velocity / 127;
    const sustain = peak * 0.3;
    const cents = (hold.key - firstKey) * 100;
    if (!prior) {
      const { attack, decay } = envelopeTimes(length);
      gain.setValueAtTime(0, start);
      gain.linearRampToValueAtTime(peak, start + attack);
      gain.exponentialRampToValueAtTime(sustain, start + attack + decay);
    } else {
      if (prior.glideTo === undefined) detune.setValueAtTime(cents, start);
      if (sustain !== priorSustain) {
        gain.setValueAtTime(priorSustain, start);
        gain.linearRampToValueAtTime(sustain, start + Math.min(0.005, length / 4));
      }
    }
    if (glideTo !== undefined) {
      detune.setValueAtTime(cents, end - Math.min(0.12, length / 2));
      detune.linearRampToValueAtTime((glideTo - firstKey) * 100, end);
    }
    if (index === phrase.length - 1) {
      gain.setValueAtTime(sustain, end - envelopeTimes(length).release);
      gain.linearRampToValueAtTime(0, end);
    }
    prior = segment;
    priorSustain = sustain;
  }
}
