import type {
  PerformedContext,
  PlaybackCursor,
  PlaybackTime,
  Preview,
  PreviewBar,
  PreviewBarContext,
  PreviewHold,
} from "./player.ts";
import {
  checkedPhase,
  DEFAULT_PREVIEW_SPEED,
  effectiveTempo,
  gcd,
  integer,
  invalidPractice,
  isRecord,
  MAX_BAR_RANGE,
  optionalTokens,
  type PracticeScope,
  type PreviewLoop,
  type PreviewSpeed,
  type ScheduledHold,
  verifiedPractice,
} from "./practice.ts";
import { checkedFrame, type FramePass, PreviewClock } from "./preview-clock.ts";
import type { TrackMix } from "./track-mix.ts";

const LOOKAHEAD_SECONDS = 0.1;
const LEAD_SECONDS = 0.03;
const LEVEL_RAMP_SECONDS = 0.015;
const DEAD_STROKE_MILLISECONDS = 60;
const MAX_QUEUED_VOICES = 256;
const MAX_ACTIVE_VOICES = 64;
const MAX_SOUNDING_PARTS = 32;
const MAX_PERFORMED_BARS = 4_096;
const MAX_CONTEXT_CUTS = MAX_PERFORMED_BARS + 4_096; // Rust TempoMap::MAX_CHANGES
const MAX_CURSOR_ANCHORS = 32_768;
// An i64 numerator and u64 denominator with a separating slash.
const MAX_ONSET_LENGTH = 41;
const MAX_QUARTER_TEMPO_LENGTH = 40; // Positive i64 numerator, slash, u64 denominator.
const UNDERRUN = "MIDI preview could not schedule audio in time.";

export { MAX_BAR_RANGE, type PreviewLoop } from "./practice.ts";

interface Voice {
  readonly source: AudioScheduledSourceNode;
  readonly envelope: GainNode;
  readonly endFrame: number;
}

interface Position {
  readonly bar: number;
  readonly progress: number;
  readonly cursor?: PlaybackCursor;
  readonly time?: PlaybackTime;
  readonly performed?: PerformedContext;
  readonly compatibility?: true;
}

interface Timeline {
  readonly bars: readonly PreviewBar[];
  readonly first: number;
  readonly last: number;
  readonly from: number;
  readonly length: number;
  readonly looping: boolean;
  readonly holds: readonly ScheduledHold[];
  readonly endFrame: number;
  readonly percent: PreviewSpeed;
  readonly compatibility: boolean;
  readonly scoped: boolean;
  readonly clock: PreviewClock;
  readonly tokens?: {
    readonly bars: readonly number[];
    readonly context: readonly (readonly number[])[] | undefined;
    readonly cursor: readonly (readonly number[])[] | undefined;
  };
  readonly cursor: Preview["cursor"];
  readonly contexts: Preview["context"];
}

/** Keeps one linear transition per gain parameter. */
class SmoothedGain {
  private from: number;
  private to: number;
  private start: number | undefined;
  private silenced = false;

  constructor(
    readonly node: GainNode,
    value: number,
  ) {
    this.from = value;
    this.to = value;
    node.gain.value = value;
  }

  set(target: number, now: number): void {
    if (target === this.to) return;
    const current = this.valueAt(now);
    if (!this.silenced) {
      const gain = this.node.gain;
      // Replace the previous transition from its instantaneous gain.
      gain.cancelScheduledValues(0);
      gain.setValueAtTime(current, now);
      gain.linearRampToValueAtTime(target, now + LEVEL_RAMP_SECONDS);
    }
    this.from = current;
    this.to = target;
    this.start = now;
  }

  silence(): void {
    this.silenced = true;
    const gain = this.node.gain;
    if (this.start !== undefined) gain.cancelScheduledValues(0);
    gain.value = 0;
  }

  restore(now: number): void {
    const gain = this.node.gain;
    const end = this.start === undefined ? now : this.start + LEVEL_RAMP_SECONDS;
    if (now >= end) {
      gain.value = this.to;
    } else {
      gain.setValueAtTime(this.valueAt(now), now);
      gain.linearRampToValueAtTime(this.to, end);
    }
    this.silenced = false;
  }

  private valueAt(now: number): number {
    if (this.start === undefined) return this.to;
    const progress = Math.min(1, (now - this.start) / LEVEL_RAMP_SECONDS);
    return progress === 1 ? this.to : this.from + (this.to - this.from) * progress;
  }
}

interface PartBus {
  readonly left: SmoothedGain;
  readonly right: SmoothedGain;
}

/** One bounded graph and a rolling window on the audio sample clock. */
export class PreviewTransport {
  private readonly origin: number;
  private readonly firstAttack: number | undefined;
  private readonly master: SmoothedGain;
  private readonly normalizedGain: number;
  private readonly mixNodes: AudioNode[] = [];
  private readonly buses = new Map<string, PartBus>();
  private readonly voices = new Set<Voice>();
  private stroke: AudioBuffer | undefined;
  private nextHold = 0;
  private connected = false;
  private queuedPass: FramePass;
  private anchored: { pass: number; occurrence: number; anchors: NonNullable<Preview["cursor"]>[number] } | undefined;
  private tempo: { authored: string; effective: string } | undefined;

  constructor(
    private readonly context: BaseAudioContext,
    private readonly timeline: Timeline,
    polyphony: number,
    level: number,
    private readonly parts: ReadonlySet<string>,
    mix: TrackMix | undefined,
  ) {
    this.normalizedGain = 0.12 / Math.sqrt(polyphony);
    const soloed = validateTrackMix(parts, mix);
    if (!Number.isFinite(level) || level < 0 || level > 1) throw new Error("MIDI preview received an invalid level.");
    this.queuedPass = timeline.clock.atPass(0);
    try {
      this.master = this.createGain(this.normalizedGain * level);
      const stereo = context.createChannelMerger(2);
      this.mixNodes.push(stereo);
      stereo.connect(this.master.node);
      for (const part of new Set(timeline.holds.map((hold) => hold.part))) {
        const [leftLevel, rightLevel] = trackLevels(mix?.get(part), soloed);
        const left = this.createGain(leftLevel);
        const right = this.createGain(rightLevel);
        left.node.connect(stereo, 0, 0);
        right.node.connect(stereo, 0, 1);
        this.buses.set(part, { left, right });
      }
      this.origin = checkedFrame(this.clock() + Math.ceil(LEAD_SECONDS * context.sampleRate));
      const first = timeline.holds[0];
      this.firstAttack = first && this.outputFrame(this.queuedPass, first.start, first.startToken);
    } catch (error) {
      this.disconnectMix();
      throw error;
    }
  }

  setLevel(level: number): void {
    this.master.set(this.normalizedGain * level, this.context.currentTime);
  }

  setTrackMix(mix: TrackMix): void {
    const soloed = validateTrackMix(this.parts, mix);
    const now = this.context.currentTime;
    for (const [part, bus] of this.buses) {
      const [left, right] = trackLevels(mix.get(part), soloed);
      bus.left.set(left, now);
      bus.right.set(right, now);
    }
  }

  update(checkOutput?: () => void): Position | undefined {
    const nowFrame = this.clock();
    const elapsed = Math.max(0, nowFrame - this.origin);
    for (const voice of this.voices) {
      if (voice.endFrame <= nowFrame) this.forget(voice);
    }

    const { holds, looping, length, clock } = this.timeline;
    const horizon = checkedFrame(nowFrame + Math.ceil(LOOKAHEAD_SECONDS * this.context.sampleRate));
    let hold = holds[this.nextHold];
    while (hold) {
      const pass = this.queuedPass;
      const start = this.outputFrame(pass, hold.start, hold.startToken);
      if (start < nowFrame) throw new Error(UNDERRUN);
      if (start >= horizon || this.voices.size >= MAX_QUEUED_VOICES) break;
      const end = this.outputFrame(pass, hold.end, hold.endToken);
      this.sound(hold, start, end, checkOutput);
      this.nextHold += 1;
      if (looping && this.nextHold === holds.length) {
        this.nextHold = 0;
        this.queuedPass = clock.atPass(checkedFrame(pass.index + 1));
      }
      hold = holds[this.nextHold];
    }

    if (!looping && elapsed >= length) return undefined;
    const position = this.position(clock.atElapsed(elapsed), elapsed, nowFrame >= this.origin);
    if (!this.connected) this.attach(checkOutput);
    return position;
  }

  private attach(checkOutput?: () => void): void {
    // A native connection may stall or finish after a reentrant Stop.
    // Keep the intended mix silent until both sides of that call pass admission.
    const { node } = this.master;
    this.master.silence();
    this.attachmentTime(checkOutput);
    try {
      node.connect(this.context.destination);
      this.master.restore(this.attachmentTime(checkOutput));
      this.connected = true;
    } catch (error) {
      node.disconnect();
      throw error;
    }
  }

  private attachmentTime(checkOutput?: () => void): number {
    const { currentTime, sampleRate } = this.context;
    checkedFrame(Math.round(currentTime * sampleRate));
    checkOutput?.();
    if (this.firstAttack !== undefined && currentTime > this.firstAttack / sampleRate) {
      throw new Error(UNDERRUN);
    }
    return currentTime;
  }

  private outputFrame(pass: FramePass, frame: number, token: number): number {
    return checkedFrame(this.origin + pass.start + PreviewClock.within(pass, frame, token));
  }

  private position(pass: FramePass, elapsed: number, afterLead: boolean): Position {
    const { bars, first, last, from, tokens, contexts, percent, compatibility, endFrame } = this.timeline;
    const frame = from + (elapsed - pass.start);
    const project = (edge: number, token = 0) => PreviewClock.within(pass, edge, token);
    const barEnd = (bar: PreviewBar, index: number) => project(bar.end, tokens?.bars[index - first + 1]);
    // The audible pass is independent of the queue, which can already be on the next pass.
    let low = first;
    let high = last + 1;
    while (low < high) {
      const middle = (low + high) >>> 1;
      const at = bars[middle];
      if (at && frame >= barEnd(at, middle)) low = middle + 1;
      else high = middle;
    }
    const bar = bars[low];
    if (!bar || low > last) throw new Error("MIDI preview has no bar at this position.");
    const start = project(bar.start, tokens?.bars[low - first]);
    if (frame < start) throw new Error("MIDI preview has no bar at this position.");
    const anchors = afterLead ? this.anchorsAt(low, pass) : undefined;
    const context = afterLead ? contexts?.[low] : undefined;
    const cuts = tokens?.context?.[low - first];
    const performed = context && performedAt(context, frame, (edge, index) => project(edge, cuts?.[index]));
    if (performed && this.tempo?.authored !== performed.quarterTempo) {
      this.tempo = { authored: performed.quarterTempo, effective: effectiveTempo(performed.quarterTempo, percent) };
    }
    return {
      bar: bar.number,
      progress: (frame - start) / (barEnd(bar, low) - start),
      ...(compatibility ? { compatibility: true } : {}),
      ...(performed && this.tempo ? { performed: { meter: performed.meter, quarterTempo: this.tempo.effective } } : {}),
      ...(anchors
        ? {
            cursor: {
              occurrence: low,
              frame,
              anchors,
              timing: { rate: this.context.sampleRate, endFrame },
            },
          }
        : afterLead && this.timeline.scoped
          ? { time: { frame, rate: this.context.sampleRate, endFrame } }
          : {}),
    };
  }

  private anchorsAt(occurrence: number, pass: FramePass): NonNullable<Preview["cursor"]>[number] | undefined {
    const anchors = this.timeline.cursor?.[occurrence];
    const tokens = this.timeline.tokens?.cursor?.[occurrence - this.timeline.first];
    if (!anchors || !tokens) return anchors;
    if (this.anchored?.pass !== pass.index || this.anchored.occurrence !== occurrence) {
      this.anchored = {
        pass: pass.index,
        occurrence,
        anchors: anchors.map(([onset, frame, fraction], index) => {
          const token = tokens[index];
          if (token === undefined) throw invalidPractice();
          return [onset, PreviewClock.within(pass, frame, token), fraction];
        }),
      };
    }
    return this.anchored.anchors;
  }

  dispose(): void {
    this.disconnectMix();
    for (const voice of this.voices) {
      try {
        voice.source.stop();
      } catch {
        // The output is detached. Retire the other voices even if Stop fails.
      } finally {
        this.forget(voice);
      }
    }
  }

  private createGain(value: number): SmoothedGain {
    const node = this.context.createGain();
    this.mixNodes.push(node);
    return new SmoothedGain(node, value);
  }

  private disconnectMix(): void {
    for (const node of this.mixNodes) node.disconnect();
    this.mixNodes.length = 0;
    this.buses.clear();
  }

  private clock(): number {
    return checkedFrame(Math.round(this.context.currentTime * this.context.sampleRate));
  }

  private sound(hold: PreviewHold, startFrame: number, endFrame: number, beforeStart?: () => void): void {
    const bus = this.buses.get(hold.part);
    if (!bus) throw new Error("MIDI preview returned an invalid track route.");
    const { sampleRate } = this.context;
    let stroke: AudioBuffer | undefined;
    if (hold.dead === true) {
      this.stroke ??= deadStroke(this.context);
      stroke = this.stroke;
    }
    const start = startFrame / sampleRate;
    const end = endFrame / sampleRate;
    const length = end - start;
    const peak = hold.velocity / 127;
    const attack = Math.min(0.003, length / 4);
    const release = Math.min(0.018, length / 4);
    const decay = Math.min(0.075, (length - attack - release) / 2);

    const source = stroke ? this.context.createBufferSource() : this.context.createOscillator();
    let envelope: GainNode | undefined;
    let started = false;
    try {
      if ("frequency" in source) {
        source.type = "triangle";
        source.frequency.value = 440 * 2 ** ((hold.key - 69) / 12);
      } else {
        source.buffer = stroke ?? null;
      }
      envelope = this.context.createGain();
      envelope.gain.setValueAtTime(0, start);
      envelope.gain.linearRampToValueAtTime(peak, start + attack);
      envelope.gain.exponentialRampToValueAtTime(peak * 0.3, start + attack + decay);
      envelope.gain.setValueAtTime(peak * 0.3, end - release);
      envelope.gain.linearRampToValueAtTime(0, end);
      source.connect(envelope);
      envelope.connect(bus.left.node);
      envelope.connect(bus.right.node);
      // The audio clock may advance while this voice is being set up.
      if (this.context.currentTime > start) throw new Error(UNDERRUN);
      beforeStart?.();
      source.start(start);
      started = true;
      source.stop(end);
      const voice = { source, envelope, endFrame };
      source.onended = () => this.forget(voice);
      this.voices.add(voice);
    } catch (error) {
      try {
        if (started) source.stop();
      } finally {
        source.disconnect();
        envelope?.disconnect();
      }
      throw error;
    }
  }

  private forget(voice: Voice): void {
    if (!this.voices.delete(voice)) return;
    voice.source.onended = null;
    voice.source.disconnect();
    voice.envelope.disconnect();
  }
}

function deadStrokeFrames(rate: number): number {
  return Math.floor((rate * DEAD_STROKE_MILLISECONDS) / 1000);
}

// One mono buffer per output. Each Dead attack starts its own source from the
// beginning of this decaying, deterministic noise burst at the actual output rate.
function deadStroke(context: BaseAudioContext): AudioBuffer {
  const { sampleRate } = context;
  const buffer = context.createBuffer(1, deadStrokeFrames(sampleRate), sampleRate);
  const samples = buffer.getChannelData(0);
  let seed = 0x9e3779b9;
  for (let frame = 0; frame < samples.length; frame += 1) {
    seed ^= seed << 13;
    seed ^= seed >>> 17;
    seed ^= seed << 5;
    const noise = (seed >>> 0) / 0x80000000 - 1;
    samples[frame] = noise * (1 - frame / samples.length) ** 3;
  }
  return buffer;
}

export function transportFor(
  context: BaseAudioContext,
  preview: Preview,
  startBar: number,
  loop: PreviewLoop,
  level = 1,
  mix?: TrackMix,
  scope?: PracticeScope,
  beforeGraph?: () => void,
): PreviewTransport {
  const { holds: effectiveHolds, polyphony, parts } = validate(preview, context.sampleRate, scope !== undefined);
  const firstBar = preview.bars.findIndex((bar) => bar.number === startBar);
  const bar = preview.bars[firstBar];
  if (!bar) throw new Error("This bar has no performed occurrence.");
  const looping = loop !== false;
  const lastNumber = typeof loop === "object" ? loop.throughBar : startBar;
  const count = lastNumber - startBar + 1;
  if (!Number.isSafeInteger(count) || count < 1 || count > MAX_BAR_RANGE) {
    throw new Error(`Select between 1 and ${MAX_BAR_RANGE} bars to loop.`);
  }
  let last = firstBar;
  let to = bar.end;
  for (let offset = 1; offset < count; offset += 1) {
    const next = preview.bars[firstBar + offset];
    if (next?.number !== startBar + offset) {
      throw new Error(`Bars ${startBar}–${lastNumber} are not consecutive from the first performed bar ${startBar}.`);
    }
    last = firstBar + offset;
    to = next.end;
  }
  const from = bar.start;
  if (!looping) {
    last = preview.bars.length - 1;
    to = preview.endFrame;
  }
  const holds = effectiveHolds.flatMap((hold) =>
    hold.end <= from || hold.start >= to
      ? []
      : [
          {
            ...hold,
            start: Math.max(hold.start, from) - from,
            end: Math.min(hold.end, to) - from,
            startToken: 0,
            endToken: 0,
          },
        ],
  );
  if (looping && holds.length === 0) {
    throw new Error(
      count === 1 ? "This bar has no sounding notes to loop." : "These bars have no sounding notes to loop.",
    );
  }
  if (holds.some((hold) => hold.end - hold.start === 1)) {
    throw new Error("MIDI preview cannot play a note that lasts only one output frame.");
  }
  const received =
    scope || Object.hasOwn(preview, "practice")
      ? verifiedPractice(scope, preview.practice, firstBar, last, polyphony)
      : undefined;
  const length = to - from;
  const phase = received?.mode === "fractional" ? received.phase : undefined;
  const selectedBars = preview.bars.slice(firstBar, last + 1);
  const projection =
    received?.mode === "fractional"
      ? checkedPhase(received.phase, selectedBars, effectiveHolds, received.peak, deadStrokeFrames(context.sampleRate))
      : undefined;
  let cursor = validCursor(preview.cursor, preview.bars);
  let contexts = validContexts(preview.context, preview.bars);
  let tokens: Timeline["tokens"];
  if (phase && projection) {
    tokens = {
      bars: projection.tokens,
      cursor: optionalTokens(
        phase.cursor,
        cursor?.slice(firstBar, last + 1),
        selectedBars,
        projection.tokens,
        projection.denominator,
        (anchors) => anchors.map((anchor) => anchor[1]),
        true,
      ),
      context: optionalTokens(
        phase.context,
        contexts?.slice(firstBar, last + 1),
        selectedBars,
        projection.tokens,
        projection.denominator,
        (context) => context.cuts.map((cut) => cut[0]),
        false,
      ),
    };
    if (!tokens.cursor) cursor = undefined;
    if (!tokens.context) contexts = undefined;
  }
  const timeline: Timeline = {
    bars: preview.bars,
    first: firstBar,
    last,
    from,
    length,
    looping,
    holds: projection?.holds ?? holds,
    endFrame: preview.endFrame,
    percent: scope?.percent ?? DEFAULT_PREVIEW_SPEED,
    compatibility: received?.mode === "compatibility",
    scoped: received !== undefined,
    clock: new PreviewClock(length, projection),
    cursor,
    contexts,
    ...(tokens ? { tokens } : {}),
  };
  beforeGraph?.();
  return new PreviewTransport(context, timeline, received?.peak ?? polyphony, level, parts, mix);
}

function validPart(part: unknown): part is string {
  // Session identities are opaque, bounded ASCII tokens.
  return typeof part === "string" && /^[A-Za-z0-9_-]{1,64}$/.test(part);
}

function validateTrackMix(parts: ReadonlySet<string>, mix: TrackMix | undefined): boolean {
  if (mix === undefined) return false;
  let soloed = false;
  for (const [part, settings] of mix) {
    if (
      !validPart(part) ||
      !settings ||
      typeof settings.muted !== "boolean" ||
      typeof settings.solo !== "boolean" ||
      !Number.isInteger(settings.volume) ||
      settings.volume < 0 ||
      settings.volume > 100 ||
      !Number.isInteger(settings.pan) ||
      settings.pan < -100 ||
      settings.pan > 100
    ) {
      throw new Error("MIDI preview received invalid track mix settings.");
    }
    soloed ||= settings.solo;
  }
  for (const part of parts) {
    if (!mix.has(part)) throw new Error("MIDI preview returned a track outside the current score.");
  }
  return soloed;
}

function trackLevels(settings: ReturnType<TrackMix["get"]>, soloed: boolean): readonly [number, number] {
  if (!settings) return [1, 1];
  if (settings.muted || (soloed && !settings.solo)) return [0, 0];
  const gain = settings.volume / 100;
  const pan = settings.pan / 100;
  return [gain * (1 - Math.max(0, pan)), gain * (1 + Math.min(0, pan))];
}

function validate(
  preview: Preview,
  rate: number,
  scoped: boolean,
): { holds: PreviewHold[]; polyphony: number; parts: ReadonlySet<string> } {
  const invalid = () => new Error("MIDI preview returned an invalid performance timeline.");
  if (
    !isRecord(preview) ||
    Object.hasOwn(preview, "phase") ||
    preview.rate !== rate ||
    !integer(rate, 32_000, 192_000) ||
    !integer(preview.endFrame, 1, rate * 600) ||
    !Array.isArray(preview.holds) ||
    !integer(preview.holds.length, 1, 16_384) ||
    !Array.isArray(preview.bars) ||
    !integer(preview.bars.length, 1, MAX_PERFORMED_BARS)
  ) {
    throw invalid();
  }
  let end = 0;
  for (const bar of preview.bars) {
    if (
      !isRecord(bar) ||
      bar.start !== end ||
      !integer(bar.end, end + 1, preview.endFrame) ||
      !integer(bar.number, 1, 65_536)
    ) {
      throw invalid();
    }
    end = bar.end;
  }
  if (end !== preview.endFrame) throw invalid();

  // Scoped replies already cap Dead at its original attack. Older previews
  // still need the cap before slicing and normalization.
  const strokeFrames = deadStrokeFrames(rate);
  let priorStart = 0;
  const parts = new Set<string>();
  const holds: PreviewHold[] = [];
  for (const hold of preview.holds) {
    if (!isRecord(hold) || !validPart(hold.part)) throw new Error("MIDI preview returned an invalid track route.");
    const { part, key, velocity, start, end, dead } = hold;
    parts.add(part);
    if (parts.size > MAX_SOUNDING_PARTS) throw new Error("MIDI preview has more than 32 sounding tracks.");
    if (
      (Object.hasOwn(hold, "dead") && dead !== true) ||
      !integer(key, 0, 127) ||
      !integer(velocity, 1, 127) ||
      !integer(start, priorStart, preview.endFrame) ||
      !integer(end, start + 1, preview.endFrame)
    ) {
      throw invalid();
    }
    if (scoped && dead === true && end > start + strokeFrames) throw invalid();
    priorStart = start;
    holds.push(
      dead === true
        ? { part, key, velocity, start, end: Math.min(end, start + strokeFrames), dead }
        : { part, key, velocity, start, end },
    );
  }

  // Release before attack at a shared frame. Normalize for this score's
  // maximum possible number of simultaneous voices, including duplicate keys
  // from different parts.
  const ends = holds.map((hold) => hold.end).sort((a, b) => a - b);
  let polyphony = 0;
  let released = 0;
  for (const [index, hold] of holds.entries()) {
    while ((ends[released] ?? Number.POSITIVE_INFINITY) <= hold.start) released += 1;
    polyphony = Math.max(polyphony, index + 1 - released);
  }
  if (polyphony > MAX_ACTIVE_VOICES) throw invalid();
  return { holds, polyphony, parts };
}

function performedAt(
  context: PreviewBarContext,
  frame: number,
  project: (edge: number, index: number) => number,
): PerformedContext | undefined {
  const { meter, cuts } = context;
  // The checked first cut is at the bar start. Search for the last cut that has occurred.
  let low = 0;
  let high = cuts.length;
  while (low + 1 < high) {
    const middle = (low + high) >>> 1;
    const cut = cuts[middle];
    if (cut && project(cut[0], middle) <= frame) low = middle;
    else high = middle;
  }
  const cut = cuts[low];
  return cut && { meter, quarterTempo: cut[1] };
}

/** Drop a suspect projection as a unit, independently of cursor and sound. */
function validContexts(contexts: unknown, bars: readonly PreviewBar[]): Preview["context"] {
  if (!Array.isArray(contexts) || contexts.length !== bars.length) return undefined;
  let remaining = MAX_CONTEXT_CUTS;
  for (const [index, bar] of bars.entries()) {
    const context: unknown = contexts[index];
    if (
      !context ||
      typeof context !== "object" ||
      Array.isArray(context) ||
      !("meter" in context) ||
      !validMeter(context.meter) ||
      !("cuts" in context) ||
      !Array.isArray(context.cuts) ||
      context.cuts.length < 1 ||
      context.cuts.length > remaining
    ) {
      return undefined;
    }
    const { cuts } = context;
    remaining -= cuts.length;
    let last = bar.start - 1;
    for (const cut of cuts) {
      if (!Array.isArray(cut) || cut.length !== 2) return undefined;
      const [frame, quarterTempo] = cut;
      if (
        !Number.isSafeInteger(frame) ||
        frame <= last ||
        frame >= bar.end ||
        !wireRational(quarterTempo, MAX_QUARTER_TEMPO_LENGTH, false)
      ) {
        return undefined;
      }
      last = frame;
    }
    if (cuts[0][0] !== bar.start) return undefined;
  }
  return contexts;
}

function validMeter(meter: unknown): boolean {
  if (meter === null) return true;
  if (typeof meter !== "object" || Array.isArray(meter) || !("beats" in meter) || !("unit" in meter)) return false;
  const { beats, unit } = meter;
  return (
    typeof beats === "number" &&
    Number.isInteger(beats) &&
    beats >= 1 &&
    beats <= 255 &&
    typeof unit === "number" &&
    [1, 2, 4, 8, 16, 32, 64].includes(unit)
  );
}

type Rational = readonly [numerator: bigint, denominator: bigint];

function wireRational(text: unknown, limit: number, allowZero: boolean): Rational | undefined {
  if (
    typeof text !== "string" ||
    text.length > limit ||
    /^(?:0|[1-9][0-9]*(?:\/[1-9][0-9]*)?)$/.exec(text)?.[0] !== text ||
    (!allowZero && text === "0")
  ) {
    return undefined;
  }
  const [whole = "0", fraction] = text.split("/");
  const numerator = BigInt(whole);
  if (numerator > 9_223_372_036_854_775_807n) return undefined;
  if (fraction === undefined) return [numerator, 1n];
  const denominator = BigInt(fraction);
  return denominator >= 2n && denominator <= 18_446_744_073_709_551_615n && gcd(numerator, denominator) === 1n
    ? [numerator, denominator]
    : undefined;
}

/** A malformed or unavailable display map leaves the audio plan intact. */
function validCursor(cursor: unknown, bars: readonly PreviewBar[]): Preview["cursor"] {
  if (!Array.isArray(cursor) || cursor.length !== bars.length) return undefined;
  let remaining = MAX_CURSOR_ANCHORS;
  for (const [index, bar] of bars.entries()) {
    const anchors: unknown = cursor[index];
    if (!Array.isArray(anchors) || anchors.length < 2 || anchors.length > remaining) return undefined;
    remaining -= anchors.length;
    let lastFrame = bar.start - 1;
    let lastFraction = -1;
    let previous: Rational | undefined;
    for (const anchor of anchors) {
      if (!Array.isArray(anchor) || anchor.length !== 3) return undefined;
      const [onset, frame, fraction] = anchor;
      const rational = wireRational(onset, MAX_ONSET_LENGTH, true);
      if (
        !rational ||
        (previous && rational[0] * previous[1] <= previous[0] * rational[1]) ||
        typeof frame !== "number" ||
        !Number.isSafeInteger(frame) ||
        frame <= lastFrame ||
        frame > bar.end ||
        typeof fraction !== "number" ||
        !Number.isFinite(fraction) ||
        fraction < 0 ||
        fraction <= lastFraction ||
        fraction > 1
      ) {
        return undefined;
      }
      previous = rational;
      lastFrame = frame;
      lastFraction = fraction;
    }
    const first = anchors[0];
    if (first[0] !== "0" || first[1] !== bar.start || first[2] !== 0 || lastFrame !== bar.end || lastFraction !== 1) {
      return undefined;
    }
  }
  return cursor;
}
