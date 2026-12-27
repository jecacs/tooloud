import {
  type KeyboardEvent,
  type MouseEvent,
  memo,
  type PointerEvent,
  useEffect,
  useEffectEvent,
  useId,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { currentStop } from "../editor/editor.ts";
import {
  type OverviewChannel,
  type OverviewMeasure,
  type OverviewPart,
  type OverviewState,
  overviewWidth,
} from "../session/overview.ts";
import { activeTrack, describeActivity, playingBar, trackName } from "./overview.ts";
import type { PanelProps } from "./Panels.tsx";
import { ignoreRepeatedActivation, trackStaff } from "./TrackButtons.tsx";
import "./whole-score-map.css";

interface Cell {
  readonly track: number;
  readonly bar: number;
}

interface Location {
  readonly revision: string;
  readonly start: number;
}

interface Inspection extends Location {
  readonly cell: Cell;
}

interface PointerLocation extends Location {
  readonly clientX: number;
  readonly clientY: number;
}

function sameCell(left: Cell | null | undefined, right: Cell | null | undefined) {
  return left?.track === right?.track && left?.bar === right?.bar;
}

interface MapProps extends Pick<PanelProps, "editor" | "state" | "activateTrack"> {
  readonly overview: OverviewChannel;
  readonly first: number;
  readonly last: number;
}

const LANE = 10;
const chunkOf = (bar: number, width: number) => 1 + Math.floor((bar - 1) / width) * width;

export function WholeScoreMap(props: MapProps) {
  const { score } = props.state.page;
  const width = overviewWidth(score.parts.length);
  return width < 1 ? (
    <span className="whole-score-unavailable" role="status">
      Whole-score activity unavailable
    </span>
  ) : (
    <Timeline {...props} key={score.session} width={width} />
  );
}

function Timeline({
  overview,
  editor,
  state,
  first,
  last,
  activateTrack,
  width,
}: MapProps & { readonly width: number }) {
  const { score, staff } = state.page;
  const active = { track: activeTrack(state).index, bar: currentStop(state).number };
  const editingChunk = chunkOf(active.bar, width);
  const lastChunk = chunkOf(score.measureCount, width);
  const [page, setPage] = useState<{ readonly editingChunk: number; readonly width: number; readonly first: number }>();
  const start =
    page?.editingChunk === editingChunk && page.width === width ? Math.min(lastChunk, page.first) : editingChunk;
  const end = Math.min(start + width - 1, score.measureCount);
  const count = end - start + 1;
  const snap = useSyncExternalStore(overview.subscribe, overview.snapshot);
  const current =
    snap?.session === score.session && snap.revision === score.revision && snap.first === start && snap.count === width;
  const data = current && snap.status === "ready" ? snap.data : null;
  const failed = current && snap.status === "error";
  const scrollport = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const pointer = useRef<PointerLocation | null>(null);
  const press = useRef<{ readonly cell: Cell; readonly snapshot: OverviewState } | null>(null);
  const [focus, setFocus] = useState<Inspection | null>(null);
  const [hover, setHover] = useState<Inspection | null>(null);
  const cursor = currentCell(focus) ?? { ...active, bar: Math.max(start, Math.min(end, active.bar)) };
  const inspected = currentCell(hover) ?? cursor;
  const inspectedPart = score.parts[inspected.track];
  const activity = data?.parts[inspected.track]?.bars[inspected.bar - start];
  const section = data?.measures[inspected.bar - start]?.section;
  const activeSection = data?.measures[active.bar - start]?.section;
  const status = failed ? "Whole-score activity unavailable" : "Loading whole-score activity…";
  const instruction = useId();
  const location = useId();
  const layoutChanged = useEffectEvent(refreshHover);

  // The channel retains its current request across ordinary page and staff changes.
  useEffect(() => {
    overview.show(score, start);
  }, [overview, score, start]);
  useEffect(() => () => overview.hide(), [overview]);
  useEffect(() => {
    const lane = button.current;
    if (!lane) return;
    const observer = new ResizeObserver(() => layoutChanged());
    observer.observe(lane);
    // Resizing the window can move the lane even when its dimensions stay fixed.
    window.addEventListener("resize", layoutChanged);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", layoutChanged);
    };
  }, []);

  function onThisPage(item: Location) {
    return item.revision === score.revision && item.start === start;
  }

  function currentCell(inspection: Inspection | null) {
    return inspection && onThisPage(inspection) ? inspection.cell : null;
  }

  function clearHover() {
    pointer.current = null;
    setHover(null);
  }

  function reveal(track: number) {
    const scroller = scrollport.current;
    if (!scroller) return;
    const top = track * LANE;
    if (top < scroller.scrollTop) scroller.scrollTop = top;
    if (top + LANE > scroller.scrollTop + scroller.clientHeight) {
      scroller.scrollTop = top + LANE - scroller.clientHeight;
    }
  }

  function changeChunk(first: number) {
    setPage({ editingChunk, width, first });
    setFocus({ revision: score.revision, start: first, cell: { track: cursor.track, bar: first } });
    clearHover();
  }

  function activate(cell: Cell) {
    if (!data || overview.snapshot() !== snap || editor.state()?.page.score !== score) return;
    const point = data.measures[cell.bar - start];
    const part = score.parts[cell.track];
    if (!part || point?.number !== cell.bar || data.parts[cell.track]?.part !== part.part) return;
    const target = trackStaff(
      part.staves.map((staff) => staff.staff),
      staff,
    );
    if (target) activateTrack(target, state, { measure: point.measure, number: point.number });
  }

  function hit({ clientX, clientY }: Pick<PointerLocation, "clientX" | "clientY">): Cell | null {
    const rect = button.current?.getBoundingClientRect();
    const visible = scrollport.current?.getBoundingClientRect();
    if (
      !rect ||
      !visible ||
      clientX < rect.left ||
      clientX >= rect.right ||
      clientY < Math.max(rect.top, visible.top) ||
      clientY >= Math.min(rect.bottom, visible.bottom)
    ) {
      return null;
    }
    return {
      track: Math.floor(((clientY - rect.top) / rect.height) * score.parts.length),
      bar: start + Math.floor(((clientX - rect.left) / rect.width) * count),
    };
  }

  function refreshHover() {
    const at = pointer.current;
    if (!at || !onThisPage(at)) return;
    const cell = hit(at);
    setHover((prior) => {
      if (sameCell(cell, currentCell(prior))) return prior;
      return cell ? { revision: score.revision, start, cell } : null;
    });
  }

  function pointerMove(event: PointerEvent<HTMLButtonElement>) {
    if (!event.isPrimary) return;
    const { clientX, clientY } = event;
    pointer.current = { revision: score.revision, start, clientX, clientY };
    refreshHover();
  }

  function pointerDown(event: PointerEvent<HTMLButtonElement>) {
    if (!event.isPrimary || event.button !== 0) return;
    const cell = hit(event);
    press.current = data && snap && cell ? { snapshot: snap, cell } : null;
  }

  function click(event: MouseEvent<HTMLButtonElement>) {
    const pressed = press.current;
    press.current = null;
    const cell = event.detail === 0 ? inspected : hit(event);
    if (!cell || (event.detail !== 0 && (pressed?.snapshot !== snap || !sameCell(pressed?.cell, cell)))) return;
    setFocus({ revision: score.revision, start, cell });
    activate(cell);
  }

  function key(event: KeyboardEvent<HTMLButtonElement>) {
    if (event.nativeEvent.isComposing || event.key === "Process") return;
    ignoreRepeatedActivation(event);
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    let next = inspected;
    switch (event.key) {
      case "ArrowLeft":
        next = { ...inspected, bar: Math.max(start, inspected.bar - 1) };
        break;
      case "ArrowRight":
        next = { ...inspected, bar: Math.min(end, inspected.bar + 1) };
        break;
      case "ArrowUp":
        next = { ...inspected, track: Math.max(0, inspected.track - 1) };
        break;
      case "ArrowDown":
        next = { ...inspected, track: Math.min(score.parts.length - 1, inspected.track + 1) };
        break;
      case "Home":
        next = { ...inspected, bar: start };
        break;
      case "End":
        next = { ...inspected, bar: end };
        break;
      default:
        return;
    }
    event.preventDefault();
    event.stopPropagation();
    setFocus({ revision: score.revision, start, cell: next });
    clearHover();
    reveal(next.track);
  }

  const height = score.parts.length * LANE;
  return (
    <div className="whole-score-map" data-active-section={activeSection !== undefined || undefined}>
      <span className="whole-score-range" title={`Whole-score bars ${start} to ${end}`}>
        {start === end ? start : `${start}–${end}`}
      </span>
      {lastChunk > 1 && (
        <nav className="whole-score-pager overview-edges" aria-label="Whole-score pages">
          <PageButton label="First overview chunk" disabled={start === 1} move={() => changeChunk(1)}>
            ⇤
          </PageButton>
          <PageButton label="Previous overview chunk" disabled={start === 1} move={() => changeChunk(start - width)}>
            ‹
          </PageButton>
          <PageButton
            label="Next overview chunk"
            disabled={start === lastChunk}
            move={() => changeChunk(start + width)}
          >
            ›
          </PageButton>
          <PageButton label="Last overview chunk" disabled={start === lastChunk} move={() => changeChunk(lastChunk)}>
            ⇥
          </PageButton>
        </nav>
      )}
      <div className="whole-score-timeline">
        <div className="whole-score-scroll" ref={scrollport} onScroll={refreshHover}>
          <button
            type="button"
            ref={button}
            className="whole-score-lanes"
            aria-label="Whole-score activity"
            aria-disabled={!data}
            aria-describedby={`${instruction} ${location}`}
            onClick={click}
            onFocus={(event) => {
              if (event.currentTarget.matches(":focus-visible")) reveal(cursor.track);
            }}
            onBlur={() => setFocus(null)}
            onKeyDown={key}
            onPointerDown={pointerDown}
            onPointerMove={pointerMove}
            onPointerLeave={clearHover}
            onPointerCancel={() => {
              press.current = null;
              clearHover();
            }}
          >
            <svg
              aria-hidden="true"
              viewBox={`0 0 ${count} ${height}`}
              preserveAspectRatio="none"
              width="100%"
              height={height}
            >
              {data && (
                <>
                  <ActivityLanes parts={data.parts} measures={data.measures} />
                  <BarSpan
                    from={first}
                    to={last}
                    first={start}
                    last={end}
                    height={height}
                    className="whole-score-window"
                  />
                  {state.range?.kind === "bars" && (
                    <BarSpan
                      from={state.range.anchor.number}
                      to={state.range.focus.number}
                      first={start}
                      last={end}
                      height={height}
                      className="whole-score-selection"
                    />
                  )}
                  {active.bar >= start && active.bar <= end && (
                    <CellMark cell={active} start={start} className="whole-score-caret" />
                  )}
                  <PlaybackLine editor={editor} first={start} last={end} height={height} />
                  <CellMark cell={inspected} start={start} className="whole-score-cursor" />
                </>
              )}
            </svg>
          </button>
        </div>
        {!data && (
          <span className="whole-score-status" role="status">
            {status}
          </span>
        )}
      </div>
      {failed && (
        <button
          className="whole-score-retry"
          type="button"
          onClick={() => {
            button.current?.focus({ preventScroll: true });
            overview.retry();
          }}
        >
          Retry overview
        </button>
      )}
      <span className="panel-sr" id={instruction}>
        Left and right inspect bars. Up and down inspect tracks. Home and End inspect this page’s first and last bars.
        Enter or Space goes to the inspected bar and track.
      </span>
      <output className="whole-score-location" id={location} aria-label="Whole-score location">
        {inspectedPart && `${trackName(inspectedPart.instrument, state, inspected.track)} · Bar ${inspected.bar} · `}
        {section !== undefined && (
          <>
            Section <bdi>{section}</bdi> ·{" "}
          </>
        )}
        {activity ? describeActivity(activity) : status}
      </output>
    </div>
  );
}

function PageButton({
  label,
  disabled,
  move,
  children,
}: {
  readonly label: string;
  readonly disabled: boolean;
  readonly move: () => void;
  readonly children: string;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      disabled={disabled}
      onKeyDown={ignoreRepeatedActivation}
      onClick={move}
    >
      {children}
    </button>
  );
}

const ActivityLanes = memo(function ActivityLanes({
  parts,
  measures,
}: {
  readonly parts: readonly OverviewPart[];
  readonly measures: readonly OverviewMeasure[];
}) {
  const dividers = useId();
  const count = measures.length;
  const ticks = measures.map(({ section }, bar) => (section === undefined ? "" : `M${bar + 0.5} 0v5`)).join("");
  return (
    <>
      <defs>
        <pattern id={dividers} width="1" height={LANE} patternUnits="userSpaceOnUse">
          <path d={`M0 0v${LANE}`} className="whole-score-divider" />
        </pattern>
      </defs>
      {parts.map(({ part, bars }, index) => {
        let pitched = "";
        let strokes = "";
        let rests = "";
        for (const [bar, activity] of bars.entries()) {
          if (activity.pitches) pitched += `M${bar} 1h1v${Math.min(6, activity.pitches + 2)}h-1z`;
          if (activity.percussion) strokes += `M${bar} 1h1v2h-1z`;
          if (activity.rests) rests += `M${bar} 7h1v2h-1z`;
        }
        return (
          <g key={part} data-track={index + 1} transform={`translate(0 ${index * LANE})`}>
            <rect className="whole-score-lane" width={count} height={LANE - 1} />
            <path className="whole-score-notes" d={pitched} />
            <path className="whole-score-strokes" d={strokes} />
            <path className="whole-score-rests" d={rests} />
            {ticks && <path className="whole-score-sections" d={ticks} />}
          </g>
        );
      })}
      <rect width={count} height={LANE * parts.length} fill={`url(#${dividers})`} />
    </>
  );
});

function CellMark({
  cell,
  start,
  className,
}: {
  readonly cell: Cell;
  readonly start: number;
  readonly className: string;
}) {
  return <rect className={className} x={cell.bar - start} y={cell.track * LANE + 1} width={1} height={LANE - 2} />;
}

function BarSpan({
  from,
  to,
  first,
  last,
  height,
  className,
}: {
  readonly from: number;
  readonly to: number;
  readonly first: number;
  readonly last: number;
  readonly height: number;
  readonly className: string;
}) {
  const start = Math.max(first, Math.min(from, to));
  const end = Math.min(last, Math.max(from, to));
  return start <= end ? (
    <rect className={className} x={start - first} y={0.75} width={end - start + 1} height={height - 1.5} />
  ) : null;
}

function PlaybackLine({
  editor,
  first,
  last,
  height,
}: {
  readonly editor: PanelProps["editor"];
  readonly first: number;
  readonly last: number;
  readonly height: number;
}) {
  const bar = useSyncExternalStore(editor.subscribePlayback, () => playingBar(editor.playback()));
  if (bar === null || bar < first || bar > last) return null;
  const x = bar - first + 0.5;
  return <line className="whole-score-playing" x1={x} x2={x} y1={0} y2={height} />;
}
