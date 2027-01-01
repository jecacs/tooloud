import type { Bend, FrettedVibrato } from "@too-loud/notation-adapter";
import type { PreviewTransition } from "./fretted-phrase.ts";
import {
  type BeatCount,
  DEFAULT_PREVIEW_SPEED,
  type PracticeReceipt,
  type PracticeScope,
  type PreviewClick,
  type PreviewLoop,
  type PreviewSpeed,
  previewScope,
} from "./practice.ts";
import type { TrackMix } from "./track-mix.ts";
import { type PreviewTransport, transportFor } from "./transport.ts";

export interface PreviewCall {
  readonly session: string;
  readonly revision: string;
  readonly rate: number;
  readonly practice?: PracticeScope;
}

export interface PreviewHold {
  readonly part: string;
  readonly key: number;
  readonly velocity: number;
  readonly start: number;
  readonly end: number;
  readonly dead?: true;
  /** The key is already resolved by the session. Use the harmonic timbre for this hold. */
  readonly harmonic?: true;
  readonly bend?: Bend;
  readonly vibrato?: FrettedVibrato;
  readonly tremoloBarVibrato?: FrettedVibrato;
  readonly transition?: PreviewTransition;
}

export interface PreviewBar {
  readonly number: number;
  readonly start: number;
  readonly end: number;
}

/** A Rust-issued local offset, its absolute score frame, and its display fraction. */
export type PreviewAnchor = readonly [onset: string, frame: number, fraction: number];

type PreviewMeter = { readonly beats: number; readonly unit: number } | null;
type TempoCut = readonly [frame: number, quarterTempo: string];

export interface PreviewBarContext {
  readonly meter: PreviewMeter;
  readonly cuts: readonly TempoCut[];
}

export interface PerformedContext {
  readonly meter: PreviewMeter;
  readonly quarterTempo: string;
}

export interface Preview extends Omit<PreviewCall, "practice"> {
  readonly practice?: PracticeReceipt;
  readonly endFrame: number;
  readonly holds: readonly PreviewHold[];
  readonly bars: readonly PreviewBar[];
  readonly context?: readonly PreviewBarContext[];
  readonly cursor?: readonly (readonly PreviewAnchor[])[];
}

export interface PlaybackCursor {
  readonly occurrence: number;
  readonly frame: number;
  readonly anchors: readonly PreviewAnchor[];
  /** Display timing is available only with an approved occurrence map. */
  readonly timing?: { readonly rate: number; readonly endFrame: number };
}

export interface PlaybackTime {
  readonly frame: number;
  readonly rate: number;
  readonly endFrame: number;
}

export interface PlaybackState {
  readonly phase: "idle" | "starting" | "playing" | "error";
  readonly bar: number | null;
  readonly progress: number;
  readonly message: string | null;
  readonly cursor?: PlaybackCursor;
  readonly time?: PlaybackTime;
  readonly performed?: PerformedContext;
  readonly compatibility?: true;
  readonly countBeat?: 0 | 1 | 2 | 3 | 4;
  readonly countTotal?: BeatCount;
  readonly countMeter?: NonNullable<PreviewMeter>;
}

type Timer = ReturnType<typeof setTimeout>;
interface Output {
  readonly context: AudioContext;
  readonly cancel: () => void;
  timer?: Timer;
  transport?: PreviewTransport;
}

const idle: PlaybackState = { phase: "idle", bar: null, progress: 0, message: null };
const TICK_MS = 20;
const START_TIMEOUT_MS = 5000;
const MAX_NATURAL_DRAIN_MS = 250;
const startTimedOut = () => new Error("Audio preview did not start in time.");

function checkDeadline(deadline: number): void {
  if (performance.now() >= deadline) throw startTimedOut();
}

function closeContext(context: AudioContext): void {
  if (context.state !== "closed") {
    void context.close().catch(() => {
      // The output was already detached and its voices were disconnected.
    });
  }
}

/** Owns one Web Audio output for each explicit Play gesture. */
export class Player {
  private output: Output | undefined;
  private disposed = false;
  private activation = 0;
  private level = 1;
  private trackMix: TrackMix | undefined;

  constructor(
    private readonly prepare: (call: PreviewCall) => Promise<Preview>,
    private readonly changed: (state: PlaybackState) => void,
  ) {}

  /** Sets a normalized preview multiplier for the current or next output. */
  setLevel(level: number): void {
    if (this.disposed || !Number.isFinite(level)) return;
    const gain = Math.max(0, Math.min(1, level));
    if (gain === this.level) return;
    this.level = gain;
    const output = this.output;
    if (output?.context.state !== "running") return;
    try {
      output.transport?.setLevel(gain);
    } catch (error) {
      if (this.output === output) this.fail(error);
    }
  }

  /** Applies a complete immutable mix to the current or next preview. */
  setTrackMix(mix: TrackMix): void {
    if (this.disposed || mix === this.trackMix) return;
    this.trackMix = mix;
    const output = this.output;
    if (output?.context.state !== "running") return;
    try {
      output.transport?.setTrackMix(mix);
    } catch (error) {
      if (this.output === output) this.fail(error);
    }
  }

  async play(
    session: string,
    revision: string,
    startBar: number,
    loopBar: PreviewLoop,
    percent: PreviewSpeed = DEFAULT_PREVIEW_SPEED,
    click?: PreviewClick,
  ): Promise<void> {
    if (this.disposed) return;
    const deadline = performance.now() + START_TIMEOUT_MS;
    const activation = ++this.activation;
    this.release();
    if (this.activation !== activation) return;
    let output: Output | undefined;
    try {
      const practice = previewScope(startBar, loopBar, percent, click);
      const loop = practice?.throughBar == null ? false : { throughBar: practice.throughBar };
      if (typeof AudioContext !== "function") throw new Error("Audio output is unavailable.");
      const context = new AudioContext();
      if (this.activation !== activation) {
        closeContext(context);
        return;
      }
      let cancel = () => {};
      const cancelled = new Promise<undefined>((resolve) => {
        cancel = () => resolve(undefined);
      });
      const run: Output = { context, cancel };
      output = run;
      this.output = run;

      let hasResumed = false;
      context.onstatechange = () => {
        if (this.output === run && context.state !== "running" && (hasResumed || context.state !== "suspended")) {
          this.fail(new Error("Audio output was interrupted."));
        }
      };
      // WebKit requires this call within the initiating user gesture.
      const resumed = context.resume();
      if (this.output !== run) {
        void resumed.catch(() => {});
        return;
      }
      const timeout = new Promise<never>((_, reject) => {
        run.timer = setTimeout(() => reject(startTimedOut()), Math.max(0, deadline - performance.now()));
      });
      const starting = Promise.race([resumed, cancelled, timeout]);
      this.changed({ ...idle, phase: "starting" });
      await starting;
      if (this.output !== run) return;
      checkDeadline(deadline);
      if (context.state !== "running") throw new Error("Audio output could not start.");
      hasResumed = true;

      const rate = context.sampleRate;
      const request: PreviewCall = { session, revision, rate, ...(practice ? { practice } : {}) };
      const preview = await Promise.race([this.prepare(request), cancelled, timeout]);
      if (this.output !== run) return;
      checkDeadline(deadline);
      if (!preview || preview.session !== session || preview.revision !== revision || preview.rate !== rate) {
        throw new Error("MIDI preview does not match the requested score or output rate.");
      }

      const transport = transportFor(context, preview, startBar, loop, this.level, this.trackMix, practice, () => {
        if (this.output !== run || context.state !== "running") throw new Error("Audio output was interrupted.");
        checkDeadline(deadline);
      });
      if (this.output !== run) {
        transport.dispose();
        return;
      }
      run.transport = transport;
      checkDeadline(deadline);
      clearTimeout(run.timer);
      this.tick(run, deadline);
    } catch (error) {
      if (this.activation === activation && this.output === output) this.fail(error);
    }
  }

  stop(): void {
    const activation = ++this.activation;
    this.release();
    if (this.activation === activation && !this.disposed) this.changed(idle);
  }

  dispose(): void {
    this.disposed = true;
    this.activation += 1;
    this.release();
  }

  private tick(output: Output, deadline?: number): void {
    if (this.output !== output || !output.transport) return;
    try {
      const checkOutput = () => {
        if (this.output !== output || output.context.state !== "running")
          throw new Error("Audio output was interrupted.");
        if (deadline !== undefined) checkDeadline(deadline);
      };
      checkOutput();
      const position = output.transport.update(checkOutput);
      if (this.output !== output) return;
      if (deadline !== undefined) checkOutput();
      if (!position) {
        const latency = output.context.outputLatency;
        if (Number.isFinite(latency) && latency > 0) {
          // The graph is done. Allow its reported output queue to drain without scheduling more sound.
          output.timer = setTimeout(
            () => {
              if (this.output === output) this.stop();
            },
            Math.min(MAX_NATURAL_DRAIN_MS, Math.ceil(latency * 1000)),
          );
        } else {
          this.stop();
        }
        return;
      }
      this.changed({ phase: "playing", ...position, message: null });
      if (this.output === output) output.timer = setTimeout(() => this.tick(output), TICK_MS);
    } catch (error) {
      if (this.output === output) this.fail(error);
    }
  }

  private fail(error: unknown): void {
    const activation = ++this.activation;
    this.release();
    if (this.activation !== activation) return;
    const message =
      error && typeof error === "object" && "message" in error && typeof error.message === "string"
        ? error.message
        : "Audio preview failed.";
    this.changed({ ...idle, phase: "error", message });
  }

  private release(): void {
    const output = this.output;
    if (!output) return;
    this.output = undefined;
    clearTimeout(output.timer);
    output.cancel();
    output.context.onstatechange = null;
    output.transport?.dispose();
    closeContext(output.context);
  }
}
