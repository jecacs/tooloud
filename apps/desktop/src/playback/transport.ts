import type {
  PerformedContext,
  PlaybackCursor,
  Preview,
  PreviewBar,
  PreviewBarContext,
  PreviewHold,
} from "./player.ts";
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

export const MAX_BAR_RANGE = 64;
export type PreviewLoop = boolean | { readonly throughBar: number };

interface Voice {
  readonly source: AudioScheduledSourceNode;
  readonly envelope: GainNode;
  readonly endFrame: number;
}

interface Position {
  readonly bar: number;
  readonly progress: number;
  readonly cursor?: PlaybackCursor;
  readonly performed?: PerformedContext;
}

/** Keeps one linear transition per gain parameter. */
class SmoothedGain {
  private from: number;
  private to: number;
  private start = 0;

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
    const progress = Math.min(1, (now - this.start) / LEVEL_RAMP_SECONDS);
    const current = progress === 1 ? this.to : this.from + (this.to - this.from) * progress;
    const gain = this.node.gain;
    // Replace the previous transition from its instantaneous gain.
    gain.cancelScheduledValues(0);
    gain.setValueAtTime(current, now);
    gain.linearRampToValueAtTime(target, now + LEVEL_RAMP_SECONDS);
    this.from = current;
    this.to = target;
    this.start = now;
  }
}

interface PartBus {
  readonly left: SmoothedGain;
  readonly right: SmoothedGain;
}

/** One bounded graph and a rolling window on the audio sample clock. */
export class PreviewTransport {
  private readonly origin: number;
  private readonly master: SmoothedGain;
  private readonly normalizedGain: number;
  private readonly mixNodes: AudioNode[] = [];
  private readonly buses = new Map<string, PartBus>();
  private readonly voices = new Set<Voice>();
  private stroke: AudioBuffer | undefined;
  private nextHold = 0;
  private passStart: number;

  constructor(
    private readonly context: BaseAudioContext,
    private readonly bars: readonly PreviewBar[],
    private readonly firstBar: number,
    private readonly from: number,
    private readonly length: number,
    private readonly holds: readonly PreviewHold[],
    private readonly looping: boolean,
    polyphony: number,
    level: number,
    private readonly parts: ReadonlySet<string>,
    mix: TrackMix | undefined,
    private readonly endFrame: number,
    private readonly cursor?: Preview["cursor"],
    private readonly contexts?: Preview["context"],
  ) {
    this.normalizedGain = 0.12 / Math.sqrt(polyphony);
    const soloed = validateTrackMix(parts, mix);
    try {
      this.master = this.createGain(this.normalizedGain * level);
      const stereo = context.createChannelMerger(2);
      this.mixNodes.push(stereo);
      stereo.connect(this.master.node);
      for (const part of new Set(holds.map((hold) => hold.part))) {
        const [leftLevel, rightLevel] = trackLevels(mix?.get(part), soloed);
        const left = this.createGain(leftLevel);
        const right = this.createGain(rightLevel);
        left.node.connect(stereo, 0, 0);
        right.node.connect(stereo, 0, 1);
        this.buses.set(part, { left, right });
      }
      this.master.node.connect(context.destination);
      this.origin = this.clock() + Math.ceil(LEAD_SECONDS * context.sampleRate);
      this.passStart = this.origin;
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

  update(): Position | undefined {
    const nowFrame = this.clock();
    const elapsed = Math.max(0, nowFrame - this.origin);
    for (const voice of this.voices) {
      if (voice.endFrame <= nowFrame) this.forget(voice);
    }

    const horizon = nowFrame + Math.ceil(LOOKAHEAD_SECONDS * this.context.sampleRate);
    let hold = this.holds[this.nextHold];
    while (hold) {
      const start = this.passStart + hold.start;
      if (start < nowFrame) throw new Error(UNDERRUN);
      if (start >= horizon || this.voices.size >= MAX_QUEUED_VOICES) break;
      this.sound(hold, start, this.passStart + hold.end);
      this.nextHold += 1;
      if (this.looping && this.nextHold === this.holds.length) {
        this.nextHold = 0;
        this.passStart += this.length;
      }
      hold = this.holds[this.nextHold];
    }

    if (!this.looping && elapsed >= this.length) return undefined;
    const frame = this.from + (this.looping ? elapsed % this.length : elapsed);
    // Absolute bar ends are ordered. Search again after each wrap, independently
    // of the scheduling cursor, which can already be queuing the next pass.
    let low = this.firstBar;
    let high = this.bars.length;
    while (low < high) {
      const middle = (low + high) >>> 1;
      const at = this.bars[middle];
      if (at && frame >= at.end) low = middle + 1;
      else high = middle;
    }
    const bar = this.bars[low];
    if (!bar || frame < bar.start) throw new Error("MIDI preview has no bar at this position.");
    const anchors = nowFrame >= this.origin ? this.cursor?.[low] : undefined;
    const context = nowFrame >= this.origin ? this.contexts?.[low] : undefined;
    const performed = context && performedAt(context, frame);
    return {
      bar: bar.number,
      progress: (frame - bar.start) / (bar.end - bar.start),
      ...(performed ? { performed } : {}),
      ...(anchors
        ? {
            cursor: {
              occurrence: low,
              frame,
              anchors,
              timing: { rate: this.context.sampleRate, endFrame: this.endFrame },
            },
          }
        : {}),
    };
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
    return Math.round(this.context.currentTime * this.context.sampleRate);
  }

  private sound(hold: PreviewHold, startFrame: number, endFrame: number): void {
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
): PreviewTransport {
  const { holds: effectiveHolds, polyphony, parts } = validate(preview, context.sampleRate);
  const firstBar = preview.bars.findIndex((bar) => bar.number === startBar);
  const bar = preview.bars[firstBar];
  if (!bar) throw new Error("This bar has no performed occurrence.");
  const looping = loop !== false;
  const lastNumber = typeof loop === "object" ? loop.throughBar : startBar;
  const count = lastNumber - startBar + 1;
  if (!Number.isSafeInteger(count) || count < 1 || count > MAX_BAR_RANGE) {
    throw new Error(`Select between 1 and ${MAX_BAR_RANGE} bars to loop.`);
  }
  let lastBar = bar;
  for (let offset = 1; offset < count; offset += 1) {
    const next = preview.bars[firstBar + offset];
    if (next?.number !== startBar + offset) {
      throw new Error(`Bars ${startBar}–${lastNumber} are not consecutive from the first performed bar ${startBar}.`);
    }
    lastBar = next;
  }
  const from = bar.start;
  const to = looping ? lastBar.end : preview.endFrame;
  const holds = effectiveHolds.flatMap((hold) =>
    hold.end <= from || hold.start >= to
      ? []
      : [{ ...hold, start: Math.max(hold.start, from) - from, end: Math.min(hold.end, to) - from }],
  );
  if (looping && holds.length === 0) {
    throw new Error(
      count === 1 ? "This bar has no sounding notes to loop." : "These bars have no sounding notes to loop.",
    );
  }
  if (holds.some((hold) => hold.end - hold.start === 1)) {
    throw new Error("MIDI preview cannot play a note that lasts only one output frame.");
  }
  return new PreviewTransport(
    context,
    preview.bars,
    firstBar,
    from,
    to - from,
    holds,
    looping,
    polyphony,
    level,
    parts,
    mix,
    preview.endFrame,
    validCursor(preview.cursor, preview.bars),
    validContexts(preview.context, preview.bars),
  );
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
): { holds: PreviewHold[]; polyphony: number; parts: ReadonlySet<string> } {
  const invalid = () => new Error("MIDI preview returned an invalid performance timeline.");
  const integer = (value: number, min: number, max: number) =>
    Number.isSafeInteger(value) && value >= min && value <= max;
  if (
    preview.rate !== rate ||
    !integer(rate, 32_000, 192_000) ||
    !integer(preview.endFrame, 1, rate * 600) ||
    !integer(preview.holds.length, 1, 16_384) ||
    !integer(preview.bars.length, 1, MAX_PERFORMED_BARS)
  ) {
    throw invalid();
  }
  let end = 0;
  for (const bar of preview.bars) {
    if (bar.start !== end || !integer(bar.end, end + 1, preview.endFrame) || !integer(bar.number, 1, 65_536)) {
      throw invalid();
    }
    end = bar.end;
  }
  if (end !== preview.endFrame) throw invalid();

  // Validate raw intervals before capping Dead at its original attack. Slicing
  // and normalization both use this audible interval.
  const strokeFrames = deadStrokeFrames(rate);
  let priorStart = 0;
  const parts = new Set<string>();
  const holds = preview.holds.map((hold) => {
    if (!hold || !validPart(hold.part)) throw new Error("MIDI preview returned an invalid track route.");
    parts.add(hold.part);
    if (parts.size > MAX_SOUNDING_PARTS) throw new Error("MIDI preview has more than 32 sounding tracks.");
    if (
      ("dead" in hold && hold.dead !== true) ||
      !integer(hold.key, 0, 127) ||
      !integer(hold.velocity, 1, 127) ||
      !integer(hold.start, priorStart, preview.endFrame) ||
      !integer(hold.end, hold.start + 1, preview.endFrame)
    ) {
      throw invalid();
    }
    priorStart = hold.start;
    return hold.dead === true ? { ...hold, end: Math.min(hold.end, hold.start + strokeFrames) } : hold;
  });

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

function performedAt(context: PreviewBarContext, frame: number): PerformedContext | undefined {
  const { meter, cuts } = context;
  // The checked first cut is at the bar start. Search for the last cut that has occurred.
  let low = 0;
  let high = cuts.length;
  while (low + 1 < high) {
    const middle = (low + high) >>> 1;
    const cut = cuts[middle];
    if (cut && cut[0] <= frame) low = middle;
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
      if (!Number.isSafeInteger(frame) || frame <= last || frame >= bar.end || !validQuarterTempo(quarterTempo)) {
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

function validQuarterTempo(rate: unknown): boolean {
  if (
    typeof rate !== "string" ||
    rate.length > MAX_QUARTER_TEMPO_LENGTH ||
    /^[1-9][0-9]*(?:\/[1-9][0-9]*)?$/.exec(rate)?.[0] !== rate
  ) {
    return false;
  }
  const [whole, fraction] = rate.split("/");
  if (!whole) return false;
  let numerator = BigInt(whole);
  if (numerator > 9_223_372_036_854_775_807n) return false;
  if (fraction === undefined) return true;
  let denominator = BigInt(fraction);
  if (denominator < 2n || denominator > 18_446_744_073_709_551_615n) return false;
  while (denominator !== 0n) {
    [numerator, denominator] = [denominator, numerator % denominator];
  }
  return numerator === 1n;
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
    const onsets = new Set<string>();
    for (const anchor of anchors) {
      if (!Array.isArray(anchor) || anchor.length !== 3) return undefined;
      const [onset, frame, fraction] = anchor;
      if (
        typeof onset !== "string" ||
        onset.length === 0 ||
        onset.length > MAX_ONSET_LENGTH ||
        onsets.has(onset) ||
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
      onsets.add(onset);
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
