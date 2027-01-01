import {
  automatePhrase,
  envelopeTimes,
  phraseAttacks,
  readTransition,
  type ScheduledAttack,
  validateTransitions,
} from "./fretted-phrase.ts";
import { automateBend, pitchMotionKey, preparePitchMotion, readBend } from "./pitch-motion.ts";
import type {
  PerformedContext,
  PlaybackCursor,
  PlaybackState,
  PlaybackTime,
  Preview,
  PreviewAnchor,
  PreviewBar,
  PreviewBarContext,
  PreviewHold,
} from "./player.ts";
import {
  type ClickTick,
  checkedClicks,
  checkedPhase,
  DEFAULT_PREVIEW_SPEED,
  effectiveTempo,
  gcd,
  hasClickFields,
  integer,
  invalidPractice,
  isRecord,
  MAX_BAR_RANGE,
  optionalTokens,
  type PracticeClicks,
  type PracticeScope,
  type PreviewLoop,
  type PreviewSpeed,
  practiceCountMeter,
  verifiedPractice,
} from "./practice.ts";
import { checkedFrame, type FramePass, PreviewClock } from "./preview-clock.ts";
import type { TrackMix } from "./track-mix.ts";

const STARTUP_LOOKAHEAD_SECONDS = 0.1;
const ATTACHED_LOOKAHEAD_SECONDS = 0.25;
const LEAD_SECONDS = 0.03;
const LEVEL_RAMP_SECONDS = 0.015;
const DEAD_STROKE_MILLISECONDS = 60;
const CLICK_MILLISECONDS = 14;
const COUNT_BEATS = [0, 1, 2, 3, 4] as const;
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
  readonly endFrame: number;
  envelope?: GainNode;
  modulation?: AudioBufferSourceNode;
}

interface Position {
  readonly bar: number;
  readonly progress: number;
  readonly cursor?: PlaybackCursor;
  readonly time?: PlaybackTime;
  readonly performed?: PerformedContext;
  readonly compatibility?: true;
}

interface CountPosition {
  readonly bar: null;
  readonly progress: 0;
  readonly countBeat: NonNullable<PlaybackState["countBeat"]>;
  readonly countTotal: NonNullable<PlaybackState["countTotal"]>;
  readonly countMeter?: NonNullable<PlaybackState["countMeter"]>;
  readonly time?: never;
  readonly cursor?: never;
  readonly performed?: never;
  readonly compatibility?: never;
}

interface Timeline {
  readonly bars: readonly PreviewBar[];
  readonly first: number;
  readonly last: number;
  readonly from: number;
  readonly length: number;
  readonly looping: boolean;
  readonly attacks: readonly ScheduledAttack[];
  readonly endFrame: number;
  readonly percent: PreviewSpeed;
  readonly compatibility: boolean;
  readonly scoped: boolean;
  readonly clock: PreviewClock;
  readonly clicks?: PracticeClicks;
  readonly countMeter?: NonNullable<PlaybackState["countMeter"]>;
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
  private readonly lead: number;
  private readonly origin: number;
  private readonly firstAttack: number | undefined;
  private readonly master: SmoothedGain;
  private readonly normalizedGain: number;
  private readonly mixNodes: AudioNode[] = [];
  private readonly buses = new Map<string, PartBus>();
  private readonly voices = new Set<Voice>();
  private stroke: AudioBuffer | undefined;
  private clickBuffers: readonly [regular: AudioBuffer, accent: AudioBuffer] | undefined;
  private nextHold = 0;
  private nextClick = 0;
  private nextCount = 0;
  private connected = false;
  private attaching = false;
  private disposed = false;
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
    private readonly pitchMotion: Map<number, AudioBuffer> | undefined,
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
      for (const part of new Set(timeline.attacks.map((hold) => hold.part))) {
        const [leftLevel, rightLevel] = trackLevels(mix?.get(part), soloed);
        const left = this.createGain(leftLevel);
        const right = this.createGain(rightLevel);
        left.node.connect(stereo, 0, 0);
        right.node.connect(stereo, 0, 1);
        this.buses.set(part, { left, right });
      }
      this.lead = checkedFrame(this.clock() + Math.ceil(LEAD_SECONDS * context.sampleRate));
      this.origin = checkedFrame(this.lead + (timeline.clicks?.count.at(-1)?.end ?? 0));
      const first = timeline.attacks[0];
      this.firstAttack = timeline.clicks
        ? this.lead
        : first && this.outputFrame(this.queuedPass, first.start, first.startToken);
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

  update(checkOutput?: () => void): Position | CountPosition | undefined {
    try {
      return this.scheduleWindow(checkOutput);
    } catch (error) {
      this.dispose();
      throw error;
    }
  }

  private scheduleWindow(checkOutput?: () => void): Position | CountPosition | undefined {
    this.checkLive(checkOutput);
    const nowFrame = this.clock();
    const elapsed = Math.max(0, nowFrame - this.origin);
    for (const voice of this.voices) {
      if (voice.endFrame <= nowFrame) this.forget(voice);
    }
    this.checkLive(checkOutput);

    const { clicks, attacks, looping, length, clock } = this.timeline;
    const lookahead = this.connected ? ATTACHED_LOOKAHEAD_SECONDS : STARTUP_LOOKAHEAD_SECONDS;
    const horizon = checkedFrame(nowFrame + Math.ceil(lookahead * this.context.sampleRate));
    for (let count = clicks?.count[this.nextCount]; count; count = clicks?.count[this.nextCount]) {
      const start = checkedFrame(this.lead + count.start);
      if (!this.inWindow(start, nowFrame, horizon)) break;
      this.soundClick(count, start, checkedFrame(this.lead + count.end), checkOutput);
      this.nextCount += 1;
    }

    while (!clicks?.count[this.nextCount]) {
      const hold = attacks[this.nextHold];
      const click = clicks?.running[this.nextClick];
      if (!hold && !click) {
        if (!looping) break;
        this.queuedPass = clock.atPass(checkedFrame(this.queuedPass.index + 1));
        this.nextHold = 0;
        this.nextClick = 0;
        continue;
      }

      const pass = this.queuedPass;
      const holdStart = hold ? this.outputFrame(pass, hold.start, hold.startToken) : Number.POSITIVE_INFINITY;
      const clickStart = click ? this.outputFrame(pass, click.start, click.token) : Number.POSITIVE_INFINITY;
      if (!this.inWindow(Math.min(holdStart, clickStart), nowFrame, horizon)) break;
      if (click && clickStart <= holdStart) {
        this.soundClick(click, clickStart, this.outputFrame(pass, click.end, click.endToken), checkOutput);
        this.nextClick += 1;
      } else if (hold) {
        this.soundHold(hold, pass, holdStart, checkOutput);
        this.nextHold += 1;
      }
    }

    if (!looping && elapsed >= length) return undefined;
    if (clicks?.count.length && nowFrame < this.origin) {
      const beat = clicks.count.findLastIndex(({ start }) => nowFrame >= this.lead + start) + 1;
      if (!this.connected) this.attach(checkOutput);
      const { countMeter } = this.timeline;
      return {
        bar: null,
        progress: 0,
        countBeat: COUNT_BEATS[beat] ?? 0,
        countTotal: clicks.countTotal,
        ...(countMeter ? { countMeter } : {}),
      };
    }
    const position = this.position(clock.atElapsed(elapsed), elapsed, nowFrame >= this.origin);
    if (!this.connected) this.attach(checkOutput);
    return position;
  }

  private inWindow(start: number, now: number, horizon: number): boolean {
    if (start < now) throw new Error(UNDERRUN);
    return start < horizon && this.voices.size < MAX_QUEUED_VOICES;
  }

  private attach(checkOutput?: () => void): void {
    // A native connection may stall or finish after a reentrant Stop.
    // Keep the intended mix silent until both sides of that call pass admission.
    const { node } = this.master;
    this.master.silence();
    this.attachmentTime(checkOutput);
    this.attaching = true;
    try {
      node.connect(this.context.destination);
      this.master.restore(this.attachmentTime(checkOutput));
      this.checkLive(checkOutput);
      this.connected = true;
    } catch (error) {
      if (this.disposed) {
        node.disconnect();
      } else {
        this.attaching = false;
        this.dispose();
      }
      throw error;
    } finally {
      this.attaching = false;
    }
  }

  private attachmentTime(checkOutput?: () => void): number {
    const { currentTime, sampleRate } = this.context;
    checkedFrame(Math.round(currentTime * sampleRate));
    this.checkLive(checkOutput);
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
        anchors: Object.freeze(
          anchors.map(([onset, frame, fraction], index) => {
            const token = tokens[index];
            if (token === undefined) throw invalidPractice();
            return Object.freeze<PreviewAnchor>([onset, PreviewClock.within(pass, frame, token), fraction]);
          }),
        ),
      };
    }
    return this.anchored.anchors;
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.disconnectMix();
    for (const voice of this.voices) this.forget(voice, true);
    this.pitchMotion?.clear();
  }

  private createGain(value: number): SmoothedGain {
    const node = this.context.createGain();
    this.mixNodes.push(node);
    return new SmoothedGain(node, value);
  }

  private disconnectMix(): void {
    // A reentrant Stop cannot detach a destination connection that is still in flight.
    for (const node of this.mixNodes) {
      if (!this.attaching || node !== this.master.node) node.disconnect();
    }
    this.mixNodes.length = 0;
    this.buses.clear();
  }

  private clock(): number {
    return checkedFrame(Math.round(this.context.currentTime * this.context.sampleRate));
  }

  private soundHold(hold: ScheduledAttack, pass: FramePass, startFrame: number, checkOutput?: () => void): void {
    const bus = this.buses.get(hold.part);
    if (!bus) throw new Error("MIDI preview returned an invalid track route.");
    const { sampleRate } = this.context;
    const last = hold.phrase?.at(-1)?.hold ?? hold;
    const endFrame = this.outputFrame(pass, last.end, last.endToken);
    if (hold.phrase) {
      const phrase = hold.phrase;
      const source = this.context.createOscillator();
      const voice: Voice = { source, endFrame };
      this.schedule(voice, startFrame, checkOutput, () => {
        source.type = "triangle";
        source.frequency.value = 440 * 2 ** ((hold.key - 69) / 12);
        const envelope = this.context.createGain();
        voice.envelope = envelope;
        automatePhrase(source.detune, envelope.gain, phrase, hold.key, sampleRate, (frame, token) =>
          this.outputFrame(pass, frame, token),
        );
        source.connect(envelope);
        envelope.connect(bus.left.node);
        envelope.connect(bus.right.node);
      });
      return;
    }
    let stroke: AudioBuffer | undefined;
    if (hold.dead === true) {
      this.stroke ??= deadStroke(this.context);
      stroke = this.stroke;
    }
    const start = startFrame / sampleRate;
    const end = endFrame / sampleRate;
    const length = end - start;
    const peak = hold.velocity / 127;
    const { attack, decay, release } = envelopeTimes(length);
    const attackEdge = hold.originalAttack;
    const age = attackEdge
      ? PreviewClock.within(pass, hold.start, hold.startToken) -
        PreviewClock.within(pass, attackEdge.frame, attackEdge.token)
      : 0;
    const bendEnd = hold.originalEnd;
    const tail = bendEnd
      ? PreviewClock.within(pass, bendEnd.frame, bendEnd.token) - PreviewClock.within(pass, hold.end, hold.endToken)
      : 0;
    const motionKey = pitchMotionKey(hold);
    const modulation = this.pitchMotion?.get(motionKey);
    if (motionKey !== 0 && !modulation) throw new Error("Audio preview could not prepare pitch motion.");

    const source = stroke ? this.context.createBufferSource() : this.context.createOscillator();
    const voice: Voice = { source, endFrame };
    this.schedule(
      voice,
      startFrame,
      checkOutput,
      () => {
        if ("frequency" in source) {
          source.type = hold.harmonic === true ? "sine" : "triangle";
          source.frequency.value = 440 * 2 ** ((hold.key - 69) / 12);
          if (hold.bend) automateBend(source.detune, hold.bend, sampleRate, { startFrame, endFrame, age, tail });
          if (modulation) {
            const control = this.context.createBufferSource();
            voice.modulation = control;
            control.buffer = modulation;
            control.loop = true;
            control.connect(source.detune);
          }
        } else {
          source.buffer = stroke ?? null;
        }
        const envelope = this.context.createGain();
        voice.envelope = envelope;
        envelope.gain.setValueAtTime(0, start);
        envelope.gain.linearRampToValueAtTime(peak, start + attack);
        envelope.gain.exponentialRampToValueAtTime(peak * 0.3, start + attack + decay);
        envelope.gain.setValueAtTime(peak * 0.3, end - release);
        envelope.gain.linearRampToValueAtTime(0, end);
        source.connect(envelope);
        envelope.connect(bus.left.node);
        envelope.connect(bus.right.node);
      },
      (age % sampleRate) / sampleRate,
    );
  }

  private soundClick(tick: ClickTick, startFrame: number, boundary: number, checkOutput?: () => void): void {
    this.clickBuffers ??= [clickBuffer(this.context, 0.43), clickBuffer(this.context, 0.75)];
    const buffer = tick.accent ? this.clickBuffers[1] : this.clickBuffers[0];
    const naturalEnd = checkedFrame(startFrame + buffer.length);
    const endFrame = Math.min(boundary, naturalEnd);
    this.checkLive(checkOutput);
    const source = this.context.createBufferSource();
    const voice: Voice = { source, endFrame };
    this.schedule(voice, startFrame, checkOutput, () => {
      source.buffer = buffer;
      if (endFrame === naturalEnd) {
        source.connect(this.master.node);
      } else {
        // A very short beat can end before the buffer's natural decay.
        const { sampleRate } = this.context;
        const end = endFrame / sampleRate;
        const release = Math.min(0.002, (endFrame - startFrame) / (2 * sampleRate));
        const envelope = this.context.createGain();
        voice.envelope = envelope;
        envelope.gain.setValueAtTime(1, end - release);
        envelope.gain.linearRampToValueAtTime(0, end);
        source.connect(envelope);
        envelope.connect(this.master.node);
      }
    });
  }

  private checkLive(checkOutput?: () => void): void {
    checkOutput?.();
    if (this.disposed) throw new Error("Audio output was interrupted.");
  }

  private checkStart(start: number, checkOutput?: () => void): void {
    // The audio clock may advance while a node is being set up.
    if (this.context.currentTime > start) throw new Error(UNDERRUN);
    this.checkLive(checkOutput);
  }

  private schedule(
    voice: Voice,
    startFrame: number,
    checkOutput: (() => void) | undefined,
    connect: () => void,
    phaseOffset = 0,
  ): void {
    const { source, endFrame } = voice;
    const { sampleRate } = this.context;
    const start = startFrame / sampleRate;
    let attemptedStart = false;
    let attemptedModulation = false;
    try {
      this.checkLive(checkOutput);
      connect();
      if (voice.modulation) {
        this.checkStart(start, checkOutput);
        attemptedModulation = true;
        voice.modulation.start(start, phaseOffset);
      }
      this.checkStart(start, checkOutput);
      attemptedStart = true;
      source.start(start);
      this.checkLive(checkOutput);
      source.stop(endFrame / sampleRate);
      this.checkLive(checkOutput);
      voice.modulation?.stop(endFrame / sampleRate);
      if (voice.modulation) this.checkLive(checkOutput);
      source.onended = () => this.forget(voice);
      this.voices.add(voice);
    } catch (error) {
      this.retire(voice, attemptedStart, attemptedModulation);
      throw error;
    }
  }

  private forget(voice: Voice, stop = false): void {
    if (this.voices.delete(voice)) this.retire(voice, stop);
  }

  private retire(voice: Voice, stop: boolean, stopModulation = stop): void {
    voice.source.onended = null;
    voice.source.disconnect();
    voice.modulation?.disconnect();
    voice.envelope?.disconnect();
    if (stop) stopSource(voice.source);
    if (stopModulation && voice.modulation) stopSource(voice.modulation);
  }
}

function stopSource(source: AudioScheduledSourceNode): void {
  try {
    source.stop();
  } catch {
    // The source is detached. Retire the other sources even if Stop fails.
  }
}

function clickBuffer(context: BaseAudioContext, level: number): AudioBuffer {
  const { sampleRate } = context;
  const length = Math.ceil((sampleRate * CLICK_MILLISECONDS) / 1000);
  const buffer = context.createBuffer(1, length, sampleRate);
  const samples = buffer.getChannelData(0);
  // Two damped partials give this short percussion strike a sharp attack.
  for (let frame = 0; frame < length; frame += 1) {
    const seconds = frame / sampleRate;
    const strike = 0.65 * Math.sin(2 * Math.PI * 1520 * seconds) + 0.35 * Math.sin(2 * Math.PI * 2670 * seconds);
    samples[frame] = level * strike * (1 - frame / (length - 1)) ** 4;
  }
  return buffer;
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
  const {
    bars,
    endFrame,
    holds: effectiveHolds,
    polyphony,
    parts,
  } = validate(preview, context.sampleRate, scope !== undefined);
  const firstBar = bars.findIndex((bar) => bar.number === startBar);
  const bar = bars[firstBar];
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
    const next = bars[firstBar + offset];
    if (next?.number !== startBar + offset) {
      throw new Error(`Bars ${startBar}–${lastNumber} are not consecutive from the first performed bar ${startBar}.`);
    }
    last = firstBar + offset;
    to = next.end;
  }
  const from = bar.start;
  if (!looping) {
    last = bars.length - 1;
    to = endFrame;
  }
  const holds = effectiveHolds.flatMap((hold, index) =>
    hold.end <= from || hold.start >= to
      ? []
      : [
          {
            ...hold,
            index,
            start: Math.max(hold.start, from) - from,
            end: Math.min(hold.end, to) - from,
            startToken: 0,
            endToken: 0,
            ...(hold.start < from && (hold.bend || hold.vibrato || hold.tremoloBarVibrato)
              ? { originalAttack: { frame: hold.start - from, token: 0 } }
              : {}),
            ...(hold.end > to && hold.bend ? { originalEnd: { frame: hold.end - from, token: 0 } } : {}),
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
      ? verifiedPractice(scope, preview.practice, firstBar, last, polyphony, effectiveHolds)
      : undefined;
  const length = to - from;
  const phase = received?.mode === "fractional" ? received.phase : undefined;
  const selectedBars = bars.slice(firstBar, last + 1);
  const projection =
    received?.mode === "fractional"
      ? checkedPhase(received.phase, selectedBars, effectiveHolds, received.peak, deadStrokeFrames(context.sampleRate))
      : undefined;
  const selectedHolds = projection?.holds ?? holds;
  const clicks =
    scope?.click && received
      ? checkedClicks(
          scope.click,
          received.beats,
          received.beatCounts,
          selectedBars,
          phase?.beats,
          scope.click === "countIn" ? undefined : projection,
        )
      : undefined;
  let cursor = validCursor(preview.cursor, bars);
  let contexts = validContexts(preview.context, bars);
  // Count uses the first-pass row even when recurring display tokens are unavailable.
  const countMeter = clicks?.count.length
    ? practiceCountMeter(contexts?.[firstBar]?.meter, clicks.countTotal)
    : undefined;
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
    bars,
    first: firstBar,
    last,
    from,
    length,
    looping,
    attacks: phraseAttacks(selectedHolds),
    endFrame,
    percent: scope?.percent ?? DEFAULT_PREVIEW_SPEED,
    compatibility: received?.mode === "compatibility",
    scoped: received !== undefined,
    clock: new PreviewClock(length, projection),
    ...(clicks ? { clicks } : {}),
    ...(countMeter ? { countMeter } : {}),
    cursor,
    contexts,
    ...(tokens ? { tokens } : {}),
  };
  beforeGraph?.();
  // Fill the bounded cache before the transport captures its 30 ms quiet lead.
  const pitchMotion = preparePitchMotion(context, selectedHolds, beforeGraph);
  return new PreviewTransport(context, timeline, received?.peak ?? polyphony, level, parts, mix, pitchMotion);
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

function invalidTimeline(): Error {
  return new Error("MIDI preview returned an invalid performance timeline.");
}

function pitchWidth(hold: Record<string, unknown>, key: "vibrato" | "tremoloBarVibrato"): PreviewHold["vibrato"] {
  if (!(key in hold)) return undefined;
  const field = Object.getOwnPropertyDescriptor(hold, key);
  if (!field || !Object.hasOwn(field, "value")) throw invalidTimeline();
  const width = field.value;
  if (width !== "slight" && width !== "wide") throw invalidTimeline();
  return width;
}

function readHarmonic(hold: object): PreviewHold["harmonic"] {
  if (!("harmonic" in hold)) return undefined;
  const field = Object.getOwnPropertyDescriptor(hold, "harmonic");
  if (!field || !Object.hasOwn(field, "value") || field.value !== true) throw invalidTimeline();
  return true;
}

function validate(preview: Preview, rate: number, scoped: boolean) {
  if (
    !isRecord(preview) ||
    Object.hasOwn(preview, "phase") ||
    "harmonic" in preview ||
    hasClickFields(preview) ||
    preview.rate !== rate ||
    !integer(rate, 32_000, 192_000)
  ) {
    throw invalidTimeline();
  }
  const { endFrame, holds: offeredHolds, bars: offeredBars } = preview;
  if (
    !integer(endFrame, 1, rate * 600) ||
    !Array.isArray(offeredHolds) ||
    !integer(offeredHolds.length, 1, 16_384) ||
    !Array.isArray(offeredBars) ||
    !integer(offeredBars.length, 1, MAX_PERFORMED_BARS)
  ) {
    throw invalidTimeline();
  }
  const bars: PreviewBar[] = [];
  let end = 0;
  for (const bar of offeredBars) {
    if (!isRecord(bar) || "harmonic" in bar) throw invalidTimeline();
    const { start, end: boundary, number } = bar;
    if (start !== end || !integer(boundary, end + 1, endFrame) || !integer(number, 1, 65_536)) throw invalidTimeline();
    bars.push({ start, end: boundary, number });
    end = boundary;
  }
  if (end !== endFrame) throw invalidTimeline();

  // Scoped replies already cap Dead at its original attack. Older previews
  // still need the cap before slicing and normalization.
  const strokeFrames = deadStrokeFrames(rate);
  let priorStart = 0;
  const parts = new Set<string>();
  const holds: PreviewHold[] = [];
  for (const hold of offeredHolds) {
    if (!isRecord(hold) || !validPart(hold.part)) throw new Error("MIDI preview returned an invalid track route.");
    const { part, key, velocity, start, end, dead } = hold;
    const harmonic = readHarmonic(hold);
    const vibrato = pitchWidth(hold, "vibrato");
    const tremoloBarVibrato = pitchWidth(hold, "tremoloBarVibrato");
    const bend = readBend(hold);
    const transition = readTransition(hold, offeredHolds.length - 1);
    parts.add(part);
    if (parts.size > MAX_SOUNDING_PARTS) throw new Error("MIDI preview has more than 32 sounding tracks.");
    if (
      Object.hasOwn(hold, "tremolo_bar_vibrato") ||
      (Object.hasOwn(hold, "dead") && dead !== true) ||
      (dead === true && (vibrato !== undefined || tremoloBarVibrato !== undefined)) ||
      (harmonic === true &&
        (dead === true || vibrato !== undefined || tremoloBarVibrato !== undefined || bend !== undefined)) ||
      !integer(key, 0, 127) ||
      (bend !== undefined &&
        (dead === true ||
          vibrato !== undefined ||
          tremoloBarVibrato !== undefined ||
          bend.some(([, height]) => 2 * key + height > 254))) ||
      !integer(velocity, 1, 127) ||
      !integer(start, priorStart, endFrame) ||
      !integer(end, start + (harmonic === true ? 2 : 1), endFrame)
    ) {
      throw invalidTimeline();
    }
    if (scoped && dead === true && end > start + strokeFrames) throw invalidTimeline();
    priorStart = start;
    holds.push(
      dead === true
        ? {
            part,
            key,
            velocity,
            start,
            end: Math.min(end, start + strokeFrames),
            dead,
            ...(transition && { transition }),
          }
        : {
            part,
            key,
            velocity,
            start,
            end,
            ...(harmonic && { harmonic }),
            ...(bend && { bend }),
            ...(vibrato ? { vibrato } : {}),
            ...(tremoloBarVibrato ? { tremoloBarVibrato } : {}),
            ...(transition && { transition }),
          },
    );
  }
  validateTransitions(holds);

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
  if (polyphony > MAX_ACTIVE_VOICES) throw invalidTimeline();
  return { bars, endFrame, holds, polyphony, parts };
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
  const checked: PreviewBarContext[] = [];
  let remaining = MAX_CONTEXT_CUTS;
  for (const [index, bar] of bars.entries()) {
    const context: unknown = contexts[index];
    if (!isRecord(context)) return undefined;
    const { cuts } = context;
    const meter = validMeter(context.meter);
    if (meter === undefined || !Array.isArray(cuts) || cuts.length < 1 || cuts.length > remaining) return undefined;
    remaining -= cuts.length;
    const checkedCuts: PreviewBarContext["cuts"][number][] = [];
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
      checkedCuts.push([frame, quarterTempo]);
    }
    if (checkedCuts[0]?.[0] !== bar.start) return undefined;
    checked.push({ meter, cuts: checkedCuts });
  }
  return checked;
}

function validMeter(meter: unknown): PreviewBarContext["meter"] | undefined {
  if (meter === null) return null;
  if (!isRecord(meter)) return undefined;
  const { beats, unit } = meter;
  if (!integer(beats, 1, 255) || typeof unit !== "number" || ![1, 2, 4, 8, 16, 32, 64].includes(unit)) {
    return undefined;
  }
  // The transport can publish this owned meter on successive positions.
  return Object.freeze({ beats, unit });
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
  const checked: (readonly PreviewAnchor[])[] = [];
  let remaining = MAX_CURSOR_ANCHORS;
  for (const [index, bar] of bars.entries()) {
    const anchors: unknown = cursor[index];
    if (!Array.isArray(anchors) || anchors.length < 2 || anchors.length > remaining) return undefined;
    remaining -= anchors.length;
    const row: PreviewAnchor[] = [];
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
      row.push(Object.freeze<PreviewAnchor>([onset, frame, fraction]));
    }
    const first = row[0];
    if (first?.[0] !== "0" || first[1] !== bar.start || first[2] !== 0 || lastFrame !== bar.end || lastFraction !== 1) {
      return undefined;
    }
    // Positions reuse accepted anchor rows until the audible occurrence changes.
    checked.push(Object.freeze(row));
  }
  return checked;
}
