import { useSyncExternalStore } from "react";
import type { TrackPreview } from "../editor/track-mix.ts";
import { ignoreRepeatedActivation } from "./TrackButtons.tsx";
import "./track-mix.css";

export function TrackMixHead() {
  return (
    <span className="track-mix-columns" aria-hidden="true">
      <span className="track-mix-title">Track</span>
      <span className="track-mix-heading">Vol.</span>
      <span className="track-mix-heading">Pan</span>
    </span>
  );
}

export function TrackMix({ track, name }: { readonly track: TrackPreview; readonly name: string }) {
  const { muted, solo, volume, pan } = useSyncExternalStore(track.subscribe, track.snapshot);
  return (
    <>
      <button
        type="button"
        className="track-mix-mute"
        aria-label={`Mute ${name}`}
        title={`Mute ${name}`}
        aria-pressed={muted}
        onKeyDown={ignoreRepeatedActivation}
        onClick={() => track.update({ muted: !track.snapshot().muted })}
      >
        M
      </button>
      <button
        type="button"
        className="track-mix-solo"
        aria-label={`Solo ${name}`}
        title={`Solo ${name}`}
        aria-pressed={solo}
        onKeyDown={ignoreRepeatedActivation}
        onClick={() => track.update({ solo: !track.snapshot().solo })}
      >
        S
      </button>
      <Fader kind="volume" name={name} value={volume} change={(volume) => track.update({ volume })} />
      <Fader kind="pan" name={name} value={pan} change={(pan) => track.update({ pan })} />
    </>
  );
}

function Fader({
  kind,
  name,
  value,
  change,
}: {
  readonly kind: "volume" | "pan";
  readonly name: string;
  readonly value: number;
  readonly change: (value: number) => void;
}) {
  const volume = kind === "volume";
  const label = `preview ${kind} for ${name}`;
  const accessible = `Preview ${kind} for ${name}`;
  const valueText = volume
    ? `${value}%`
    : value === 0
      ? "Center"
      : `${Math.abs(value)}% ${value < 0 ? "left" : "right"}`;
  const visible = volume ? `${value}%` : value === 0 ? "C" : `${value < 0 ? "L" : "R"}${Math.abs(value)}`;
  const reset = volume ? 100 : 0;
  const resetTitle = `Reset ${label} to ${volume ? "100%" : "center"}`;
  return (
    <span className="track-mix-fader">
      <input
        type="range"
        aria-label={accessible}
        aria-valuetext={valueText}
        title={`${accessible} · ${valueText}`}
        min={volume ? 0 : -100}
        max={100}
        step={1}
        value={value}
        onChange={(event) => change(event.currentTarget.valueAsNumber)}
      />
      <button
        type="button"
        className="track-mix-value"
        aria-label={`Reset ${label}`}
        title={resetTitle}
        onKeyDown={ignoreRepeatedActivation}
        onClick={() => change(reset)}
      >
        {visible}
      </button>
    </span>
  );
}
