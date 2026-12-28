import type { Name, ScoreWindow } from "@too-loud/notation-adapter";
import {
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  useCallback,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { currentStop, type Editor } from "../editor/editor.ts";
import { gestureFor } from "../editor/keys.ts";
import type { OverviewChannel, OverviewMeasure } from "../session/overview.ts";
import type { BarPoint } from "../session/protocol.ts";
import { InstrumentIcon } from "./InstrumentIcon.tsx";
import { containsBar } from "./MeasureSelection.tsx";
import { activeTrack, barOverview, describeActivity, type OverviewBar, playingBar, trackName } from "./overview.ts";
import type { PanelProps } from "./Panels.tsx";
import { TrackActionOpener } from "./TrackActions.tsx";
import { ignoreRepeatedActivation, trackStaff } from "./TrackButtons.tsx";
import { TrackMix, TrackMixHead } from "./TrackMix.tsx";
import { WholeScoreMap } from "./WholeScoreMap.tsx";

type Row = Name | null;
interface MapFocus {
  readonly row: Row;
  readonly number: number;
}

interface Drag {
  readonly pointer: number;
  readonly control: HTMLButtonElement;
  readonly listeners: AbortController;
  readonly source: ScoreWindow;
  readonly anchor: BarPoint;
  readonly row: string | undefined;
  moved: boolean;
}

interface GlobalTrackActions {
  readonly disabled: boolean;
  readonly expanded: HTMLButtonElement | null;
  readonly open: (button: HTMLButtonElement, entry: "add" | "row", stillBound: () => boolean) => boolean;
}

const mapTarget = (element: EventTarget | null) =>
  element instanceof Element ? element.closest<HTMLButtonElement>("button[data-map-bar]") : null;

function plainClick(event: MouseEvent): boolean {
  return (
    !event.defaultPrevented &&
    event.button === 0 &&
    !event.shiftKey &&
    !event.altKey &&
    !event.ctrlKey &&
    !event.metaKey
  );
}

export function GlobalView({
  editor,
  state,
  focusScore,
  activateTrack,
  goToBar,
  overview,
  onMapPointerChanged,
  trackActions,
}: PanelProps & {
  readonly goToBar: (bar: number) => Promise<void>;
  readonly overview?: OverviewChannel;
  readonly onMapPointerChanged: (owner: object, held: boolean) => void;
  readonly trackActions: GlobalTrackActions | null;
}) {
  const { score } = state.page;
  const range = state.range?.kind === "bars" ? state.range : null;
  const stop = currentStop(state);
  const active = stop.number;
  const tracks = useMemo(() => barOverview(score), [score]);
  const { part } = activeTrack(state);
  const allTracks = tracks.length > 1;
  const navigableRows: readonly Row[] = [
    null,
    ...tracks.filter(({ staves }) => staves.length > 0).map(({ part }) => part),
  ];
  const first = score.measures[0]?.number ?? active;
  const last = score.measures.at(-1)?.number ?? active;
  const total = score.measureCount;
  const wholeScore = overview && total > score.measures.length ? overview : null;
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const [roving, setRoving] = useState<{ session: string; staff: string; active: number; focus: MapFocus } | null>(
    null,
  );
  const tabStop =
    roving?.session === score.session &&
    roving.staff === state.page.staff &&
    roving.active === active &&
    navigableRows.includes(roving.focus.row) &&
    roving.focus.number >= first &&
    roving.focus.number <= last
      ? roving.focus
      : { row: part.part, number: active };
  const tracking = useRef<Drag | null>(null);
  const suppressClick = useRef(false);
  const secondaryTrackLabel = useRef<HTMLButtonElement | null>(null);
  const [preview, setPreview] = useState<{ source: ScoreWindow; anchor: BarPoint; focus: BarPoint } | null>(null);
  const drag = preview?.source === score ? preview : null;

  const retireMapPointer = useCallback(
    (gesture: Drag, cancel = false) => {
      if (tracking.current !== gesture) return;
      tracking.current = null;
      gesture.listeners.abort();
      if (cancel) {
        suppressClick.current = true;
        if (gesture.control.isConnected && gesture.control.hasPointerCapture(gesture.pointer)) {
          gesture.control.releasePointerCapture(gesture.pointer);
        }
      }
      onMapPointerChanged(gesture, false);
      setPreview(null);
    },
    [onMapPointerChanged],
  );

  useLayoutEffect(() => {
    const gesture = tracking.current;
    if (gesture && (gesture.source !== score || !gesture.control.isConnected)) retireMapPointer(gesture, true);
  }, [score, retireMapPointer]);

  useLayoutEffect(
    () => () => {
      const gesture = tracking.current;
      if (gesture) retireMapPointer(gesture, true);
    },
    [retireMapPointer],
  );

  function openTrackAction(
    button: HTMLButtonElement,
    entry: "add" | "row",
    rowPart = part.part,
    staff = state.page.staff,
  ) {
    return trackActions?.open(button, entry, () => {
      const live = editor.state();
      return live === state && staff === live.page.staff && rowPart === activeTrack(live).part.part;
    });
  }

  function goTo(bar: number) {
    const origin = document.activeElement;
    void goToBar(bar).then(() => {
      const live = editor.state();
      if (
        live?.page.score.session === score.session &&
        live.page.staff === state.page.staff &&
        currentStop(live).number === bar &&
        document.activeElement === origin
      ) {
        focusScore();
      }
    });
  }

  function selectRange(anchor: BarPoint, focus: BarPoint, source: ScoreWindow) {
    editor.setFollowing(false);
    const previous = editor.state()?.range;
    const origin = document.activeElement;
    void editor.selectBars(anchor, focus, source).then(() => {
      const live = editor.state();
      if (
        live?.page.score === source &&
        live.page.staff === state.page.staff &&
        live.range?.kind === "bars" &&
        live.range !== previous &&
        live.range.anchor.measure === anchor.measure &&
        live.range.focus.measure === focus.measure &&
        document.activeElement === origin
      )
        focusScore();
    });
  }

  function select(point: BarPoint, extend: boolean) {
    const anchor = extend ? (range?.anchor ?? { measure: stop.measure, number: stop.number }) : point;
    selectRange(anchor, point, score);
  }

  function selectSection(marker: OverviewMeasure) {
    const origin = document.activeElement;
    void editor.selectSection(marker, score).then((selected) => {
      if (selected && document.activeElement === origin) focusScore();
    });
  }

  function pointFor(button: HTMLButtonElement | null) {
    const head = score.measures.find(({ number }) => number === Number(button?.dataset.mapBar));
    return head && { number: head.number, measure: head.measure };
  }

  function mapPointerDown(event: PointerEvent<HTMLElement>) {
    if (!event.isPrimary || event.button !== 0 || tracking.current) return;
    suppressClick.current = false;
    if (event.pointerType === "touch") return;
    const button = mapTarget(event.target);
    const point = pointFor(button);
    if (!button || !point || event.shiftKey) return;
    button.setPointerCapture(event.pointerId);
    const gesture: Drag = {
      pointer: event.pointerId,
      control: button,
      listeners: new AbortController(),
      source: score,
      anchor: point,
      row: button.dataset.mapRow,
      moved: false,
    };
    tracking.current = gesture;
    onMapPointerChanged(gesture, true);
    const { signal } = gesture.listeners;
    const cancel = () => retireMapPointer(gesture, true);
    const outsideMap = (event: globalThis.PointerEvent) => {
      if (event.pointerId === gesture.pointer && (event.type !== "lostpointercapture" || event.target === button)) {
        cancel();
      }
    };
    // The map handles an ordinary release first. A release outside its tree can only cancel.
    window.addEventListener("pointerup", outsideMap, { signal });
    window.addEventListener("pointercancel", outsideMap, { signal });
    window.addEventListener("lostpointercapture", outsideMap, { signal });
    window.addEventListener("blur", cancel, { signal });
    document.addEventListener("visibilitychange", cancel, { signal });
  }

  function dragTarget(event: PointerEvent<HTMLElement>) {
    const button = mapTarget(document.elementFromPoint(event.clientX, event.clientY));
    return button && event.currentTarget.contains(button)
      ? { point: pointFor(button), row: button.dataset.mapRow }
      : null;
  }

  function mapPointerMove(event: PointerEvent<HTMLElement>) {
    const gesture = tracking.current;
    if (!gesture || gesture.pointer !== event.pointerId || gesture.source !== score) return;
    const target = dragTarget(event)?.point;
    gesture.moved ||= target !== undefined && target.measure !== gesture.anchor.measure;
    if (!gesture.moved) return;
    setPreview((prior) =>
      target && prior?.focus.measure === target.measure
        ? prior
        : target
          ? { source: gesture.source, anchor: gesture.anchor, focus: target }
          : null,
    );
  }

  function mapPointerEnd(event: PointerEvent<HTMLElement>) {
    const gesture = tracking.current;
    if (!gesture || gesture.pointer !== event.pointerId || event.target !== gesture.control) return;
    if (event.type !== "pointerup" || gesture.source !== score) {
      retireMapPointer(gesture, true);
      return;
    }
    const target = dragTarget(event);
    const click = !gesture.moved && target?.point?.measure === gesture.anchor.measure && target?.row === gesture.row;
    suppressClick.current = !click;
    if (target?.point && gesture.moved) {
      selectRange(gesture.anchor, target.point, gesture.source);
    }
    retireMapPointer(gesture);
  }

  function preventDragClick(event: MouseEvent) {
    if (!suppressClick.current || event.detail === 0) return;
    suppressClick.current = false;
    event.preventDefault();
    event.stopPropagation();
  }

  function mapKey(event: KeyboardEvent<HTMLButtonElement>, point: BarPoint, row: Row) {
    if (event.nativeEvent.isComposing || event.key === "Process") return;
    const gesture = gestureFor({ ...event, repeat: false }, undefined, "map");
    if (
      gesture?.do === "bars" ||
      gesture?.do === "delete" ||
      gesture?.do === "eraseDigit" ||
      (event.repeat && (event.key === "Enter" || event.key === " "))
    ) {
      // Musical mutations belong to the score. Arrow focus can be on a different bar from its caret.
      event.preventDefault();
      return;
    }
    if (
      gesture &&
      (gesture.do === "extendBars" ||
        gesture.do === "extendBarsTo" ||
        gesture.do === "selectAllBars" ||
        (state.range && gesture.do === "cancel"))
    ) {
      event.preventDefault();
      if (event.repeat) return;
      editor.setFollowing(false);
      if ((gesture.do === "extendBars" || gesture.do === "extendBarsTo") && !range && point.number !== active) {
        void editor.selectBars(point, point, score).then(() => {
          const live = editor.state();
          if (
            live?.page.score === score &&
            live.range?.kind === "bars" &&
            live.range.anchor.measure === point.measure &&
            live.range.focus.measure === point.measure
          ) {
            void editor.perform(gesture);
          }
        });
      } else void editor.perform(gesture);
      return;
    }
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    let target: MapFocus = { row, number: point.number };
    switch (event.key) {
      case "ArrowLeft":
        target = { row, number: Math.max(first, point.number - 1) };
        break;
      case "ArrowRight":
        target = { row, number: Math.min(last, point.number + 1) };
        break;
      case "ArrowUp":
        target = { row: navigableRows[Math.max(0, navigableRows.indexOf(row) - 1)] ?? null, number: point.number };
        break;
      case "ArrowDown":
        target = {
          row: navigableRows[Math.min(navigableRows.length - 1, navigableRows.indexOf(row) + 1)] ?? null,
          number: point.number,
        };
        break;
      case "Home":
        target = { row, number: first };
        break;
      case "End":
        target = { row, number: last };
        break;
      default:
        return;
    }
    const button = buttons.current.get(`${target.row ?? ""} ${target.number}`);
    if (!button) return;
    event.preventDefault();
    button.focus();
  }

  function mapButton(point: BarPoint, row: Row) {
    const number = point.number;
    const key = `${row ?? ""} ${number}`;
    return {
      ref: (button: HTMLButtonElement | null) => {
        if (button) buttons.current.set(key, button);
        else buttons.current.delete(key);
      },
      "data-map-bar": number,
      "data-map-row": row ?? undefined,
      "data-range": Boolean(range && containsBar(range, number)) || undefined,
      "data-drag": Boolean(drag && containsBar(drag, number)) || undefined,
      tabIndex: tabStop.number === number && tabStop.row === row ? 0 : -1,
      onFocus: () => setRoving({ session: score.session, staff: state.page.staff, active, focus: { row, number } }),
      onKeyDown: (event: KeyboardEvent<HTMLButtonElement>) => mapKey(event, point, row),
    };
  }

  return (
    <section className="global-view" aria-label="Global view" data-track-actions={Boolean(trackActions) || undefined}>
      <div className="overview-heading" data-whole-score={Boolean(wholeScore) || undefined}>
        <div className="overview-title">
          <h2>Global view</h2>
          {trackActions && (
            <TrackActionOpener
              label="Add guitar"
              add
              disabled={trackActions.disabled || tracks.length >= 8}
              expanded={trackActions.expanded}
              open={(button) => openTrackAction(button, "add")}
            />
          )}
        </div>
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
        {wholeScore && (
          <WholeScoreMap
            overview={wholeScore}
            editor={editor}
            state={state}
            first={first}
            last={last}
            activateTrack={activateTrack}
          />
        )}
        <PlaybackLabel editor={editor} first={first} last={last} />
      </div>
      <nav
        className="overview-map"
        aria-label="Score bar map"
        onPointerDown={mapPointerDown}
        onPointerMove={mapPointerMove}
        onPointerUp={mapPointerEnd}
        onPointerCancel={mapPointerEnd}
        onLostPointerCapture={mapPointerEnd}
        onClickCapture={preventDragClick}
      >
        <table
          style={{ minWidth: `calc(var(--overview-track-size) + ${score.measures.length} * var(--overview-bar-min))` }}
        >
          <colgroup>
            <col className="overview-track-column" />
            <col span={score.measures.length} />
          </colgroup>
          <thead>
            <tr>
              <th scope="col" className="overview-track" aria-label="Track">
                <TrackMixHead />
              </th>
              {score.measures.map(({ measure, number, section }) => {
                const point = { measure, number };
                const label = `Select bar ${number}${allTracks ? " on all tracks" : ""}`;
                const marker = section === undefined ? undefined : `Section ${section}`;
                return (
                  <th scope="col" key={measure}>
                    <button
                      {...mapButton(point, null)}
                      className="overview-number"
                      data-active-bar={number === active || undefined}
                      data-section={marker !== undefined || undefined}
                      type="button"
                      aria-label={label}
                      aria-description={marker}
                      aria-pressed={Boolean(range && containsBar(range, number))}
                      title={marker === undefined ? label : `${label} · ${marker}`}
                      onClick={(event) => {
                        if (section !== undefined && event.detail > 1 && plainClick(event)) return;
                        select(point, event.shiftKey);
                      }}
                      onDoubleClick={(event) => {
                        if (section !== undefined && plainClick(event)) selectSection({ ...point, section });
                      }}
                    >
                      {number}
                    </button>
                  </th>
                );
              })}
            </tr>
          </thead>
          <tbody>
            {tracks.map(({ part, instrument, staves, bars }, index) => {
              const current = staves.includes(state.page.staff);
              const staff = trackStaff(staves, state.page.staff);
              const name = trackName(instrument, state, index);
              const track = editor.trackPreview(score, part);
              const rowActions = current && staff && trackActions;
              return (
                <tr
                  key={part}
                  data-track={index + 1}
                  data-active={current || undefined}
                  data-staffless={!staff || undefined}
                >
                  <th
                    scope="row"
                    className="overview-track"
                    aria-label={allTracks ? name : `1 ${name}`}
                    aria-description={staff ? undefined : "No score staff"}
                  >
                    <div className="track-mix-columns">
                      <fieldset
                        className="overview-track-identity"
                        onContextMenu={
                          rowActions
                            ? (event) => {
                                const button =
                                  event.currentTarget.querySelector<HTMLButtonElement>(".track-actions-opener");
                                if (!event.defaultPrevented && button && openTrackAction(button, "row", part, staff)) {
                                  event.preventDefault();
                                }
                              }
                            : undefined
                        }
                      >
                        {allTracks && staff ? (
                          <button
                            type="button"
                            className="track-button overview-track-label"
                            aria-label={`Select track ${index + 1}`}
                            aria-pressed={current}
                            onKeyDown={ignoreRepeatedActivation}
                            onMouseDown={(event) => {
                              if (event.button === 0) secondaryTrackLabel.current = null;
                              else if (event.button === 2) secondaryTrackLabel.current = event.currentTarget;
                            }}
                            onContextMenu={(event) => {
                              secondaryTrackLabel.current = event.currentTarget;
                            }}
                            onClick={(event) => {
                              // A secondary press can still deliver a primary compatibility click.
                              const secondary = secondaryTrackLabel.current === event.currentTarget;
                              secondaryTrackLabel.current = null;
                              if (event.button === 0 && (event.detail === 0 || !secondary)) activateTrack(staff, state);
                            }}
                          >
                            <InstrumentIcon kind={instrument.kind} />
                            <span className="overview-track-name" title={name}>
                              {name}
                            </span>
                          </button>
                        ) : (
                          <span className="overview-track-label">
                            <InstrumentIcon kind={instrument.kind} />
                            {!allTracks && (
                              <>
                                <span className="overview-track-number">1</span>{" "}
                              </>
                            )}
                            <span className="overview-track-name" title={name}>
                              {name}
                            </span>
                          </span>
                        )}
                        {rowActions && (
                          <TrackActionOpener
                            label={`Track actions for ${name}`}
                            disabled={rowActions.disabled}
                            expanded={rowActions.expanded}
                            open={(button) => openTrackAction(button, "row", part, staff)}
                          />
                        )}
                      </fieldset>
                      {track && <TrackMix track={track} name={`track ${index + 1} (${name})`} />}
                    </div>
                  </th>
                  {bars.map((bar) => {
                    const { measure, number } = bar;
                    const activeBar = number === active || undefined;
                    if (!staff) return <td key={measure} data-active-bar={activeBar} />;
                    const point = { measure, number };
                    const section = score.measures[number - first]?.section;
                    const activity = describeActivity(bar);
                    const summary = section === undefined ? activity : `Section ${section} · ${activity}`;
                    const label = allTracks ? `Go to track ${index + 1} bar ${number}` : `Go to bar ${number}`;
                    return (
                      <td key={measure} data-active-bar={activeBar}>
                        <button
                          {...mapButton(point, part)}
                          type="button"
                          className="overview-bar"
                          aria-label={label}
                          aria-description={summary}
                          aria-current={current && number === active ? "location" : undefined}
                          title={`${allTracks ? `${name} · ` : ""}Bar ${number} · ${summary}`}
                          onClick={(event) => {
                            if (event.shiftKey) select(point, true);
                            else activateTrack(staff, state, point);
                          }}
                        >
                          <ActivityBlock bar={bar} />
                          <PlaybackCursor editor={editor} bar={number} />
                        </button>
                      </td>
                    );
                  })}
                </tr>
              );
            })}
          </tbody>
        </table>
      </nav>
      <PreviewLevel editor={editor} allTracks={allTracks} />
    </section>
  );
}

function ActivityBlock({ bar }: { readonly bar: OverviewBar }) {
  const notes = bar.pitches + bar.percussion;
  return (
    <span className="overview-activity" aria-hidden="true">
      {notes > 0 && (
        <span className="overview-notes">
          <span className="overview-density" style={{ width: `${Math.min(92, 22 + notes * 9)}%` }} />
        </span>
      )}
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
      {bar < first || bar > last ? " · outside the score map page" : ""}
    </span>
  );
}

function PreviewLevel({ editor, allTracks }: { readonly editor: Editor; readonly allTracks: boolean }) {
  const masterLabel = useId();
  const { muted, volume } = useSyncExternalStore(editor.subscribeLevel, editor.previewLevel);
  return (
    <fieldset className="overview-master" aria-labelledby={masterLabel}>
      <span className="overview-master-label" id={masterLabel}>
        Master
      </span>
      <fieldset className="overview-preview">
        <legend className="panel-sr">Preview level</legend>
        <div className="overview-preview-controls">
          <button
            type="button"
            aria-label="Mute preview"
            aria-pressed={muted}
            onClick={() => editor.togglePreviewMute()}
          >
            Mute
          </button>
          <label>
            <span>{allTracks ? "Shared preview volume" : "Preview volume"}</span>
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
    </fieldset>
  );
}
