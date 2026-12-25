import { type KeyboardEvent, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { currentStop, type Editor } from "../editor/editor.ts";
import { barOverview, instrumentName, type OverviewBar, playingBar } from "./overview.ts";
import type { PanelProps } from "./Panels.tsx";

export function GlobalView({ editor, state, focusScore }: PanelProps) {
  const { score } = state.page;
  const { number: active } = currentStop(state);
  const tracks = useMemo(() => barOverview(score), [score]);
  const first = score.measures[0]?.number ?? active;
  const last = score.measures.at(-1)?.number ?? active;
  const total = score.measureCount;
  const buttons = useRef(new Map<number, HTMLButtonElement>());
  const [roving, setRoving] = useState<{ session: string; staff: string; active: number; bar: number } | null>(null);
  const tabStop =
    roving?.session === score.session && roving.staff === state.page.staff && roving.active === active
      ? roving.bar
      : active;

  function goTo(bar: number) {
    void editor.perform({ do: "goto", bar });
    focusScore();
  }

  function moveFocus(event: KeyboardEvent<HTMLButtonElement>, bar: number) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    let target: number;
    switch (event.key) {
      case "ArrowLeft":
        target = Math.max(first, bar - 1);
        break;
      case "ArrowRight":
        target = Math.min(last, bar + 1);
        break;
      case "Home":
        target = first;
        break;
      case "End":
        target = last;
        break;
      default:
        return;
    }
    const button = buttons.current.get(target);
    if (!button) return;
    event.preventDefault();
    setRoving({ session: score.session, staff: state.page.staff, active, bar: target });
    button.focus();
  }

  return (
    <section className="global-view" aria-label="Global view">
      <div className="overview-heading">
        <h2>Global view</h2>
        <nav className="overview-edges" aria-label="Bar window">
          <WindowButton kind="leftEnd" label="First bar in the score" disabled={active === 1} move={() => goTo(1)} />
          <WindowButton kind="left" label="Previous window" disabled={first === 1} move={() => goTo(first - 1)} />
          <span className="overview-range">
            {first === last ? first : `${first}–${last}`} of {total}
          </span>
          <WindowButton kind="right" label="Next window" disabled={last === total} move={() => goTo(last + 1)} />
          <WindowButton
            kind="rightEnd"
            label="Last bar in the score"
            disabled={active === total}
            move={() => goTo(total)}
          />
        </nav>
        <PlaybackLabel editor={editor} first={first} last={last} />
      </div>
      <nav className="overview-map" aria-label="Score bar map">
        <table style={{ minWidth: `calc(var(--overview-track-size) + ${score.measures.length * 35}px)` }}>
          <colgroup>
            <col className="overview-track-column" />
            <col span={score.measures.length} />
          </colgroup>
          <thead>
            <tr>
              <th scope="col" className="overview-track">
                Track
              </th>
              {score.measures.map(({ measure, number }) => (
                <th scope="col" key={measure}>
                  {number}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {tracks.map(({ part, instrument, staves, bars }, index) => {
              const activeTrack = staves.includes(state.page.staff);
              return (
                <tr key={part} data-active={activeTrack || undefined}>
                  <th scope="row" className="overview-track">
                    <span className="overview-swatch" aria-hidden="true" />
                    <span className="overview-track-number">{index + 1}</span> {instrumentName(instrument, state.score)}
                  </th>
                  {bars.map((bar) => {
                    const summary = describeActivity(bar);
                    return (
                      <td key={bar.measure}>
                        {activeTrack ? (
                          <button
                            ref={(button) => {
                              if (button) buttons.current.set(bar.number, button);
                              else buttons.current.delete(bar.number);
                            }}
                            type="button"
                            className="overview-bar"
                            aria-label={`Go to bar ${bar.number}`}
                            aria-description={summary}
                            aria-current={bar.number === active ? "location" : undefined}
                            title={`Bar ${bar.number} · ${summary}`}
                            tabIndex={bar.number === tabStop ? 0 : -1}
                            onKeyDown={(event) => moveFocus(event, bar.number)}
                            onClick={() => goTo(bar.number)}
                          >
                            <ActivityBlock bar={bar} />
                            <PlaybackCursor editor={editor} bar={bar.number} />
                          </button>
                        ) : (
                          <span className="overview-bar" title={summary}>
                            <span className="panel-sr">{summary}</span>
                            <ActivityBlock bar={bar} />
                          </span>
                        )}
                      </td>
                    );
                  })}
                </tr>
              );
            })}
          </tbody>
        </table>
      </nav>
      <PreviewLevel editor={editor} />
    </section>
  );
}

function describeActivity({ pitches, percussion, rests }: OverviewBar): string {
  const activity = [];
  if (pitches) activity.push(`${pitches} ${pitches === 1 ? "pitched note" : "pitched notes"}`);
  if (percussion) activity.push(`${percussion} percussion ${percussion === 1 ? "hit" : "hits"}`);
  if (rests) activity.push(`${rests} ${rests === 1 ? "rest" : "rests"}`);
  return activity.join(", ") || "Empty";
}

function ActivityBlock({ bar }: { readonly bar: OverviewBar }) {
  const notes = bar.pitches + bar.percussion;
  return (
    <span className="overview-activity" aria-hidden="true">
      {notes > 0 && <span className="overview-notes" style={{ width: `${Math.min(96, 22 + notes * 9)}%` }} />}
      {bar.rests > 0 && <span className="overview-rest" />}
    </span>
  );
}

function WindowButton({
  kind,
  label,
  disabled,
  move,
}: {
  readonly kind: "leftEnd" | "left" | "right" | "rightEnd";
  readonly label: string;
  readonly disabled: boolean;
  readonly move: () => void;
}) {
  const left = kind === "left" || kind === "leftEnd";
  return (
    <button type="button" aria-label={label} title={label} disabled={disabled} onClick={move}>
      <svg viewBox="0 0 16 16" width="13" height="13" aria-hidden="true" fill="none" stroke="currentColor">
        <path d={left ? "M10 3 5 8l5 5" : "m6 3 5 5-5 5"} />
        {kind === "leftEnd" && <path d="M3 3v10" />}
        {kind === "rightEnd" && <path d="M13 3v10" />}
      </svg>
    </button>
  );
}

function PlaybackCursor({ editor, bar }: { readonly editor: Editor; readonly bar: number }) {
  const progress = useSyncExternalStore(editor.subscribePlayback, () => {
    const playback = editor.playback();
    return playingBar(playback) === bar ? playback.progress : null;
  });
  return progress === null ? null : (
    <span className="overview-playing" aria-hidden="true">
      <span className="overview-playhead" style={{ left: `${progress * 100}%` }} />
    </span>
  );
}

function PlaybackLabel({
  editor,
  first,
  last,
}: {
  readonly editor: Editor;
  readonly first: number;
  readonly last: number;
}) {
  const bar = useSyncExternalStore(editor.subscribePlayback, () => playingBar(editor.playback()));
  if (bar === null) return null;
  return (
    <span className="overview-playing-label">
      Playing {bar}
      {bar < first || bar > last ? " · off-page" : ""}
    </span>
  );
}

function PreviewLevel({ editor }: { readonly editor: Editor }) {
  const { muted, volume } = useSyncExternalStore(editor.subscribeLevel, editor.previewLevel);
  return (
    <fieldset className="overview-preview">
      <legend className="panel-sr">Preview level</legend>
      <div className="overview-preview-controls">
        <button type="button" aria-label="Mute preview" aria-pressed={muted} onClick={() => editor.togglePreviewMute()}>
          Mute
        </button>
        <label>
          <span>Preview volume</span>
          <input
            type="range"
            min={0}
            max={100}
            step={1}
            value={volume}
            onChange={(event) => editor.setPreviewVolume(event.currentTarget.valueAsNumber)}
          />
        </label>
        <output aria-hidden="true">{volume}%</output>
      </div>
    </fieldset>
  );
}
