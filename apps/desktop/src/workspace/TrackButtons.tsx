import type { Name } from "@too-loud/notation-adapter";
import type { KeyboardEvent } from "react";
import type { EditorState } from "../editor/editor.ts";
import type { BarPoint } from "../session/protocol.ts";
import { activeTrack, trackName } from "./overview.ts";

export type ActivateTrack = (staff: Name, source: EditorState, point?: BarPoint) => void;

/** Native button activation may start from one deliberate, non-composing key press. */
export function ignoreRepeatedActivation(event: KeyboardEvent<HTMLButtonElement>) {
  if (
    (event.repeat || event.nativeEvent.isComposing || event.keyCode === 229) &&
    (event.key === "Enter" || event.key === " ")
  )
    event.preventDefault();
}

export function trackStaff(staves: readonly Name[], active: Name): Name | undefined {
  return staves.includes(active) ? active : staves[0];
}

export function TrackButtons({
  state,
  activateTrack,
}: {
  readonly state: EditorState;
  readonly activateTrack: ActivateTrack;
}) {
  const { score, staff } = state.page;
  if (score.parts.length < 2) return null;
  const active = activeTrack(state).index;
  return (
    <fieldset className="track-buttons" aria-label="Score tracks">
      {score.parts.map((part, index) => {
        const target = trackStaff(
          part.staves.map((staff) => staff.staff),
          staff,
        );
        if (!target) return null;
        return (
          <button
            type="button"
            className="track-button"
            data-track={index + 1}
            key={part.part}
            aria-label={`Select track ${index + 1}`}
            aria-pressed={index === active}
            onKeyDown={ignoreRepeatedActivation}
            onClick={() => activateTrack(target, state)}
          >
            <span className="overview-swatch" aria-hidden="true" />
            {trackName(part.instrument, state, index)}
          </button>
        );
      })}
    </fieldset>
  );
}
