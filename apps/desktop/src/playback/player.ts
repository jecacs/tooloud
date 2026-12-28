import type { TrackMix } from "./track-mix.ts";
import { type PreviewLoop, type PreviewTransport, transportFor } from "./transport.ts";

export interface PreviewCall {
  readonly session: string;
  readonly revision: string;
  readonly rate: number;
}

export interface PreviewHold {
  readonly part: string;
  readonly key: number;
  readonly velocity: number;
  readonly start: number;
  readonly end: number;
  readonly dead?: true;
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

export interface Preview extends PreviewCall {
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

export interface PlaybackState {
  readonly phase: "idle" | "starting" | "playing" | "error";
  readonly bar: number | null;
  readonly progress: number;
  readonly message: string | null;
  readonly cursor?: PlaybackCursor;
  readonly performed?: PerformedContext;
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

/** Owns one Web Audio output for each explicit Play gesture. */
export class Player {
  private output: Output | undefined;
  private disposed = false;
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
      this.fail(error);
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
      this.fail(error);
    }
  }

  async play(session: string, revision: string, startBar: number, loopBar: PreviewLoop): Promise<void> {
    if (this.disposed) return;
    this.release();
    let output: Output | undefined;
    try {
      if (typeof AudioContext !== "function") throw new Error("Audio output is unavailable.");
      const context = new AudioContext();
      let cancel = () => {};
      const cancelled = new Promise<undefined>((resolve) => {
        cancel = () => resolve(undefined);
      });
      const run: Output = { context, cancel };
      output = run;
      this.output = run;

      // WebKit requires this call within the initiating user gesture.
      const resumed = context.resume();
      const timeout = new Promise<never>((_, reject) => {
        run.timer = setTimeout(() => reject(new Error("Audio preview did not start in time.")), START_TIMEOUT_MS);
      });
      const starting = Promise.race([resumed, cancelled, timeout]);
      this.changed({ ...idle, phase: "starting" });
      await starting;
      if (this.output !== run) return;
      if (context.state !== "running") throw new Error("Audio output could not start.");
      context.onstatechange = () => {
        if (this.output === run && context.state !== "running") {
          this.fail(new Error("Audio output was interrupted."));
        }
      };

      const request = { session, revision, rate: context.sampleRate };
      const preview = await Promise.race([this.prepare(request), cancelled, timeout]);
      if (this.output !== run) return;
      clearTimeout(run.timer);
      if (
        !preview ||
        preview.session !== session ||
        preview.revision !== revision ||
        preview.rate !== context.sampleRate
      ) {
        throw new Error("MIDI preview does not match the requested score or output rate.");
      }

      run.transport = transportFor(context, preview, startBar, loopBar, this.level, this.trackMix);
      this.tick(run);
    } catch (error) {
      if (this.output === output) this.fail(error);
    }
  }

  stop(): void {
    this.release();
    if (!this.disposed) this.changed(idle);
  }

  dispose(): void {
    this.disposed = true;
    this.release();
  }

  private tick(output: Output): void {
    if (this.output !== output || !output.transport) return;
    try {
      if (output.context.state !== "running") throw new Error("Audio output was interrupted.");
      const position = output.transport.update();
      if (!position) {
        this.stop();
        return;
      }
      this.changed({ phase: "playing", ...position, message: null });
      if (this.output === output) output.timer = setTimeout(() => this.tick(output), TICK_MS);
    } catch (error) {
      if (this.output === output) this.fail(error);
    }
  }

  private fail(error: unknown): void {
    this.release();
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
    if (output.context.state !== "closed") {
      void output.context.close().catch(() => {
        // The output was already detached and its voices were disconnected.
      });
    }
  }
}
