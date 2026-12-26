import type { ScoreWindow } from "@too-loud/notation-adapter";
import type { TrackMix } from "../playback/track-mix.ts";

type TrackSettings = NonNullable<ReturnType<TrackMix["get"]>>;
const defaults: TrackSettings = Object.freeze({ muted: false, solo: false, volume: 100, pan: 0 });

export interface TrackPreview {
  readonly snapshot: () => TrackSettings;
  readonly subscribe: (listener: () => void) => () => void;
  readonly update: (change: Partial<TrackSettings>) => void;
}

/** Listening settings belong to the open score. Each row has a stable, revocable handle. */
export class TrackPreviews {
  #tracks = new Map<string, TrackPreview>();
  #mix: TrackMix = new Map();

  constructor(private readonly changed: (mix: TrackMix) => void) {}

  get mix(): TrackMix {
    return this.#mix;
  }

  forPart(part: string): TrackPreview | undefined {
    return this.#tracks.get(part);
  }

  sync(parts: ScoreWindow["parts"], replace: boolean): void {
    if (!replace && parts.length === this.#tracks.size && parts.every(({ part }) => this.#tracks.has(part))) return;
    const tracks = new Map<string, TrackPreview>();
    const mix = new Map<string, TrackSettings>();
    for (const { part } of parts) {
      const track = (!replace && this.#tracks.get(part)) || this.#track(part);
      tracks.set(part, track);
      mix.set(part, track.snapshot());
    }
    this.#tracks = tracks;
    this.#mix = mix;
    this.changed(mix);
  }

  #track(part: string): TrackPreview {
    let settings = defaults;
    const listeners = new Set<() => void>();
    const track: TrackPreview = {
      snapshot: () => settings,
      subscribe: (listener) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      update: ({ muted = settings.muted, solo = settings.solo, volume = settings.volume, pan = settings.pan }) => {
        if (this.#tracks.get(part) !== track || !Number.isFinite(volume) || !Number.isFinite(pan)) return;
        volume = Math.round(Math.max(0, Math.min(100, volume)));
        pan = Math.round(Math.max(-100, Math.min(100, pan))) || 0;
        if (muted === settings.muted && solo === settings.solo && volume === settings.volume && pan === settings.pan)
          return;
        settings = Object.freeze({ muted, solo, volume, pan });
        this.#mix = new Map(this.#mix).set(part, settings);
        this.changed(this.#mix);
        for (const listener of listeners) listener();
      },
    };
    return track;
  }
}
