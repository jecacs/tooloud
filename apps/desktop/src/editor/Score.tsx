import {
  type Box,
  type CellBox,
  cellAt,
  type Geometry,
  type LayoutRequest,
  type LinesBox,
  linesAt,
  type NoteBox,
  noteAt,
  placeAt,
  type Renderer,
  roomOf,
  type ScoreWindow,
  type Shown,
  Stage,
  stringAt,
} from "@too-loud/notation-adapter";
import {
  type CSSProperties,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import type { BarPoint } from "../session/protocol.ts";
import { type BarDrawingGate, chooserOpen, type MeasureContext, sameBarTarget } from "../workspace/BarMenus.tsx";
import { containsBar, MeasureSelection } from "../workspace/MeasureSelection.tsx";
import { type Click, currentBar, currentStop, type Editor, type EditorState, selectedNote } from "./editor.ts";
import { gestureFor } from "./keys.ts";
import { describe, pitchText } from "./words.ts";

/** Two pages with the same key look the same, wherever the caret is. */
const drawingOf = ({ session, revision, measures }: ScoreWindow): string =>
  [session, revision, measures[0]?.measure, measures.length].join(" ");

/** The horizontal place of a caret stop inside of its cell. */
const xOf = (geometry: Geometry, cell: CellBox, within: number): number => cell.x + within * roomOf(geometry, cell);

/** The box around one string of the TAB. */
const onString = (lines: LinesBox, string: number, x: number, width = lines.gap * 1.7): Box => {
  const height = lines.gap * 1.15;
  return { x: x - width / 2, y: lines.top + (string - 1) * lines.gap - height / 2, width, height };
};

/** The fret numbers on one string of the TAB. */
const numbersOn = ({ notes }: Geometry, lines: LinesBox, string: number) =>
  notes.filter(({ view, box }) => view === "tab" && stringAt(lines, box.y + box.height / 2) === string);

/** Frames the selected number of a string, or the empty place at x. */
function frameOn(geometry: Geometry, lines: LinesBox, string: number, selected: string | null, x: number): Box {
  const numbers = numbersOn(geometry, lines, string);
  const own = numbers.find(({ note }) => note === selected)?.box;
  if (!own) return onString(lines, string, x);
  // A number that shares its string stands beside the beat.
  const center = own.x + own.width / 2;
  const frame = onString(lines, string, center);
  const air = lines.gap * 0.2;
  const isClose = ({ box }: NoteBox) => box.x < frame.x + frame.width + air && box.x + box.width > frame.x - air;
  // The frame closes around its number rather than reach for another one.
  return numbers.filter(isClose).length > 1 ? onString(lines, string, center, own.width + 2 * air) : frame;
}

interface Marks {
  readonly caret: Box;
  readonly guide: Box;
  /** The music that should be in sight together with the caret. */
  readonly around: Box;
  /** The room for a message from the left edge of the drawing. A bar wider than the window has its message inside. */
  readonly messageWidth: number;
  readonly selection: readonly NoteBox[];
  /** Notes that cannot be played as written. */
  readonly warnings: readonly NoteBox[];
  /** Where the picked string would put the note. */
  readonly offer: { readonly box: Box; readonly fret: number } | null;
}

/** Finds the places of everything that lies on top of the drawing. The window shows a part of it as wide as `room`. */
function marksOf(geometry: Geometry, state: EditorState, room: number): Marks | null {
  const { page, view, string, place, selected, problem } = state;
  const stop = currentStop(state);
  const cell = geometry.cells.find(
    (cell) =>
      cell.staff === page.staff &&
      cell.voice === page.voice &&
      cell.measure === stop.measure &&
      cell.index === stop.cell,
  );
  const inBar = geometry.lines.filter((lines) => lines.staff === page.staff && lines.measure === stop.measure);
  const lines = inBar.find((lines) => lines.view === view);
  if (!cell || !lines) return null;

  const x = xOf(geometry, cell, stop.within);
  const { right, top, gap, count } = lines;
  const bottom = top + (count - 1) * gap;
  const width = gap * 2.2;
  const selection = geometry.notes.filter(({ note }) => note === selected);
  let caret: Box;
  if (view === "tab") caret = frameOn(geometry, lines, string, selected, x);
  // Drums have no pitch to point at, so the caret spans the staff.
  else if (currentBar(state).ladder.length === 0)
    caret = { x: x - width / 2, y: top - gap, width, height: bottom - top + 2 * gap };
  else {
    // Chord heads can be shifted sideways. Follow the selected head while the caret is on its pitch.
    const head = selection.find(({ view }) => view === "staff")?.box;
    const center = head && placeAt(lines, head.y + head.height / 2) === place ? head.x + head.width / 2 : x;
    caret = { x: center - width / 2, y: bottom - (place * gap) / 2 - gap * 0.8, width, height: gap * 1.6 };
  }

  const highest = Math.min(...inBar.map((lines) => lines.top));
  const lowest = Math.max(...inBar.map((lines) => lines.top + (lines.count - 1) * lines.gap));
  const guide = { x, y: highest, width: 0, height: lowest - highest };
  // A line shows from its clef. A dense bar reaches out of the window, and its clef comes back with its first beat.
  const fits = right <= room;
  const start = fits || (cell.index === 0 && stop.within === 0) ? 0 : x;
  const tab = inBar.find((lines) => lines.view === "tab");
  const picked = problem?.kind === "choose" ? problem.choices[problem.picked] : undefined;
  const bad = unplayable(page.score);
  return {
    caret,
    guide,
    around: { ...guide, x: start, width: (fits ? right : x) - start },
    messageWidth: Math.max(room, right),
    selection,
    warnings: geometry.notes.filter(({ note }) => bad.has(note)),
    offer: tab && picked ? { box: onString(tab, picked.string, x), fret: picked.fret } : null,
  };
}

function unplayable(score: ScoreWindow): Set<string> {
  const cells = score.parts.flatMap(({ staves }) =>
    staves.flatMap(({ bars }) => bars.flatMap(({ voices }) => voices.flatMap(({ cells }) => cells))),
  );
  const notes = cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : []));
  return new Set(notes.filter(({ diagnostics }) => diagnostics.length > 0).map(({ note }) => note));
}

/** Finds what lies under the pointer, in the names of the drawing on the screen. */
function clickAt({ score, layout }: Shown, { page }: EditorState, x: number, y: number): Click | null {
  const { geometry } = layout;
  // Ledger lines carry a note far from its staff, so the note itself comes first.
  const hit = noteAt(geometry, x, y);
  const home = hit && geometry.cells.find(({ event }) => event === hit.event);
  if (hit && home) {
    const { staff, measure, onset } = home;
    return { score, view: hit.view, staff, measure, onset, inside: null, string: null, place: null, note: hit.note };
  }
  const lines = linesAt(geometry, x, y);
  if (!lines) return null;
  const { staff, measure, view } = lines;
  const cell = cellAt(geometry, staff, page.voice, measure, x);
  if (!cell) return null;
  const [string, place] = [stringAt(lines, y), placeAt(lines, y)];
  // Beside numbers that share the string, the nearer one is meant.
  const away = ({ box }: NoteBox) => Math.abs(box.x + box.width / 2 - x);
  const numbers = string === null ? [] : numbersOn(geometry, lines, string).filter(({ event }) => event === cell.event);
  const [nearer] = numbers.length > 1 ? numbers.sort((a, b) => away(a) - away(b)) : [];
  const note = nearer?.note ?? null;
  const click = { score, view, staff, measure, string, place, note };
  if (staff !== page.staff) {
    const inside = { cell: cell.index, within: (x - cell.x) / roomOf(geometry, cell) };
    return { ...click, onset: cell.onset, inside };
  }
  // Empty time has more places than cells, so take the nearest one.
  const distance = (stop: { within: number }) => Math.abs(xOf(geometry, cell, stop.within) - x);
  const nearest = page.stops
    .filter((stop) => stop.measure === measure && stop.cell === cell.index)
    .sort((a, b) => distance(a) - distance(b))[0];
  return { ...click, onset: nearest?.onset ?? cell.onset, inside: null };
}

const at = ({ x, y, width, height }: Box) => ({ left: x, top: y, width, height });

/** A note has at most one box in each view. */
const boxes = (className: string, notes: readonly NoteBox[]) =>
  notes.map(({ note, view, box }) => <div key={`${note} ${view}`} className={className} style={at(box)} />);

interface Props {
  readonly editor: Editor;
  readonly state: EditorState;
  readonly scale: number;
  readonly createRenderer: () => Renderer;
  readonly onMeasureContext: (context: MeasureContext) => void;
  readonly drawingGate: RefObject<BarDrawingGate | null>;
}

interface Installed {
  readonly request: LayoutRequest;
  readonly shown: Shown;
}

/** The sheet: the drawing, the marks on it, the keyboard and the pointer. */
export function Score({ editor, state, scale, createRenderer, onMeasureContext, drawingGate }: Props) {
  const sheet = useRef<HTMLDivElement>(null);
  const host = useRef<HTMLDivElement>(null);
  const around = useRef<HTMLDivElement>(null);
  const caret = useRef<HTMLDivElement>(null);
  const message = useRef<HTMLDivElement>(null);
  const contextTicket = useRef(0);
  const [stage, setStage] = useState<Stage | null>(null);
  const [installed, setInstalled] = useState<Installed | null>(null);
  const [width, setWidth] = useState(0);
  const [height, setHeight] = useState(0);
  const [failure, setFailure] = useState<string | null>(null);
  const [barWait, setBarWait] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const { score } = state.page;
  const drawing = drawingOf(score);
  // biome-ignore lint/correctness/useExhaustiveDependencies: requests follow the drawing, and a retry asks for another layout
  const request = useMemo(() => ({ score, width, scale }), [drawing, width, scale, attempt]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the sheet keeps its first renderer
  useLayoutEffect(() => {
    const [outer, inner] = [sheet.current, host.current];
    if (!outer || !inner) return;
    const created = new Stage(inner, createRenderer());
    setStage(created);
    const observer = new ResizeObserver(() => {
      setWidth(inner.clientWidth);
      setHeight(outer.clientHeight);
    });
    observer.observe(outer);
    observer.observe(inner);
    outer.focus();
    return () => {
      observer.disconnect();
      created.dispose();
    };
  }, []);

  useLayoutEffect(() => {
    if (!stage || request.width === 0) return;
    let active = true;
    stage.show(request).then(
      (result) => {
        // A layout that came too late says nothing about the newest one.
        if (!active || !result || stage.shown !== result) return;
        // The marks move in the same frame as the drawing.
        flushSync(() => {
          setInstalled({ request, shown: result });
          setFailure(null);
          setBarWait(false);
        });
      },
      (error: unknown) => {
        if (active) setFailure(String(error));
      },
    );
    return () => {
      active = false;
    };
  }, [stage, request]);

  // Stage owns the pixels. A completion can only supply marks while its drawing is still on the page.
  const shown = stage?.shown === installed?.shown ? (installed?.shown ?? null) : null;
  const current = installed?.request === request ? shown : null;
  // Old ink keeps its last caret and selection. Input belongs to the current drawing.
  const [settled, setSettled] = useState(state);
  if (current && settled !== state) setSettled(state);
  const marked = current ? state : settled;
  const marks = shown && marksOf(shown.layout.geometry, marked, width);
  const typed = current ? state.typed : "";
  const music = current && marks;
  const question = state.problem !== null && state.problem.kind !== "refused";
  const showSeparateMessage = !music && (question || failure !== null);

  // Controls and shortcuts belong to the same visible score and measure target.
  const readyForBars = useCallback<BarDrawingGate>(
    (target) => {
      const ready = Boolean(current && stage?.shown === current && sameBarTarget(state, target));
      if (!ready) setBarWait(true);
      return ready;
    },
    [current, stage, state],
  );

  useLayoutEffect(() => {
    drawingGate.current = readyForBars;
    return () => {
      drawingGate.current = null;
    };
  }, [drawingGate, readyForBars]);

  const { x: caretX, y: caretY } = marks?.caret ?? { x: 0, y: 0 };
  // biome-ignore lint/correctness/useExhaustiveDependencies: what moves or changes has to stay in sight
  useEffect(() => {
    // The last one wins where the window has no room for all. That is the caret, unless there is a question or a
    // refusal, or the message stands apart from the music.
    const last = state.problem || showSeparateMessage ? [caret, message] : [message, caret];
    for (const mark of [around, ...last]) mark.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [caretX, caretY, shown, height, state.problem, state.waiting, showSeparateMessage]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget || event.nativeEvent.isComposing || event.key === "Process") return;
    contextTicket.current += 1;
    if ((event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) && !event.repeat && current) {
      event.preventDefault();
      const position = caret.current?.getBoundingClientRect();
      if (position) {
        openMeasureContext(currentStop(state), score, event.currentTarget, position.left, position.bottom);
      }
      return;
    }
    const gesture = gestureFor({ ...event, repeat: false });
    if (gesture) {
      event.preventDefault();
      const live = editor.state();
      const deletes = gesture.do === "delete" || gesture.do === "eraseDigit";
      const bars =
        gesture.do === "bars" ||
        gesture.do === "extendBars" ||
        gesture.do === "extendBarsTo" ||
        gesture.do === "selectAllBars" ||
        (deletes && Boolean(marked.range || state.range || live?.range));
      if (
        event.repeat &&
        (bars || deletes || gesture.do === "cancel" || gesture.do === "confirm" || gesture.do === "addTone")
      )
        return;
      if (bars && !readyForBars(live)) return;
      if (barWait) setBarWait(false);
      void editor.perform(gesture);
    } else if (event.key === " " && !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey) {
      event.preventDefault();
      if (!event.repeat) editor.togglePlayback();
    }
  };

  function pointerOnDrawing(event: MouseEvent) {
    const inner = host.current;
    // The width can change before ResizeObserver has reported it to React.
    if (
      !current ||
      stage?.shown !== current ||
      !inner ||
      inner.clientWidth !== request.width ||
      !(event.target instanceof Element) ||
      !inner.parentElement?.contains(event.target) ||
      event.target.closest(".message")
    )
      return null;
    const origin = inner.getBoundingClientRect();
    return { shown: current, x: event.clientX - origin.left, y: event.clientY - origin.top };
  }

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    contextTicket.current += 1;
    if (event.button !== 0) return;
    const pointer = pointerOnDrawing(event);
    if (!pointer) return;
    const { shown, x, y } = pointer;
    const geometry = shown.layout.geometry;
    const hit = clickAt(shown, state, x, y);
    // The thin end barline is a separate whole-measure target.
    const barline =
      !hit?.note &&
      geometry.lines.find(
        ({ right, top, gap, count }) =>
          Math.abs(x - right) <= Math.min(4, gap / 2) && y >= top - gap / 2 && y <= top + (count - 0.5) * gap,
      );
    if (event.shiftKey || barline) {
      const measure = (barline || hit || linesAt(geometry, x, y))?.measure;
      const point = shown.score.measures.find((bar) => bar.measure === measure);
      if (point) {
        event.preventDefault();
        event.currentTarget.focus({ preventScroll: true });
        const anchor = event.shiftKey ? (state.range?.anchor ?? currentStop(state)) : point;
        void editor.selectBars(anchor, point, score);
      }
      return;
    }
    if (hit) void editor.perform({ do: "click", click: hit });
  };

  function openMeasureContext(point: BarPoint, source: ScoreWindow, from: HTMLElement, x: number, y: number) {
    const ticket = ++contextTicket.current;
    const before = editor.state();
    if (
      !before ||
      chooserOpen(editor, before) ||
      before.page.score.session !== source.session ||
      before.page.score.revision !== source.revision
    )
      return;
    if (before.range && containsBar(before.range, point.number)) {
      onMeasureContext({ state: before, from, x, y });
      return;
    }
    void editor.selectBars(point, point, source).then(() => {
      const live = editor.state();
      if (
        contextTicket.current !== ticket ||
        chooserOpen(editor, live) ||
        live?.page.score.session !== source.session ||
        live.page.score.revision !== source.revision ||
        live.range?.anchor.measure !== point.measure ||
        live.range.focus.measure !== point.measure
      )
        return;
      onMeasureContext({ state: live, from, x, y });
    });
  }

  const onContextMenu = (event: MouseEvent<HTMLDivElement>) => {
    if (event.target instanceof Element && host.current?.parentElement?.contains(event.target)) event.preventDefault();
    const pointer = pointerOnDrawing(event);
    if (!pointer) return;
    const { shown, x, y } = pointer;
    const hit = clickAt(shown, state, x, y) ?? linesAt(shown.layout.geometry, x, y);
    const point = shown.score.measures.find(({ measure }) => measure === hit?.measure);
    if (!point) return;
    openMeasureContext(point, score, event.currentTarget, event.clientX, event.clientY);
  };

  const first = score.measures[0]?.number ?? 1;
  const last = first + score.measures.length - 1;
  const spoken = `Bar ${currentStop(state).number}, ${describe(state)}`;
  return (
    <div
      ref={sheet}
      className="sheet"
      role="application"
      aria-label="Score"
      aria-describedby="caret-text"
      aria-activedescendant={state.problem?.kind === "choose" ? "picked" : undefined}
      // biome-ignore lint/a11y/noNoninteractiveTabindex: the score is the editor
      tabIndex={0}
      onKeyDown={onKeyDown}
      onPointerDown={onPointerDown}
      onContextMenu={onContextMenu}
    >
      {first > 1 && <MoreBars label="Earlier bars" onUse={() => void editor.perform({ do: "goto", bar: first - 1 })} />}
      {showSeparateMessage && <Message box={message} editor={editor} state={state} guide={null} width={width} />}
      {barWait && !state.problem && (
        <p className="bar-drawing-wait" role="status">
          Wait for the score drawing before using bar commands.
        </p>
      )}
      <div className="page">
        <div ref={host} className="drawing" aria-hidden="true" />
        {shown && marks && (
          <div className="marks" aria-hidden="true">
            <div ref={around} className="around" style={at(marks.around)} />
            {marked.range && (
              <MeasureSelection score={shown.score} geometry={shown.layout.geometry} range={marked.range} />
            )}
            <div className="guide" style={at(marks.guide)} />
            {boxes("warning", marks.warnings)}
            {boxes("selection", marks.selection)}
            {current && marks.offer && (
              <div className="offer" style={{ ...at(marks.offer.box), fontSize: marks.offer.box.height * 0.95 }}>
                {marks.offer.fret}
              </div>
            )}
            <div
              ref={caret}
              className={typed ? "caret typing" : "caret"}
              style={{ ...at(marks.caret), fontSize: marks.caret.height * 0.95 }}
            >
              {typed}
            </div>
          </div>
        )}
        {music && (
          <Message box={message} editor={editor} state={state} guide={music.guide} width={music.messageWidth} />
        )}
      </div>
      {last < score.measureCount && (
        <MoreBars label="Later bars" onUse={() => void editor.perform({ do: "goto", bar: last + 1 })} />
      )}
      {failure && (
        <p className="failure" role="alert">
          The score could not be drawn. {failure}{" "}
          <button
            type="button"
            onClick={() => {
              sheet.current?.focus();
              setAttempt((previous) => previous + 1);
            }}
          >
            Try again
          </button>
        </p>
      )}
      <p id="caret-text" className="spoken" aria-live="polite">
        {spoken}
      </p>
    </div>
  );
}

/** Leads on from the end of the window, for those who scroll. The button may vanish, so the score takes the keyboard. */
function MoreBars({ label, onUse }: { label: string; onUse: () => void }) {
  return (
    <button
      type="button"
      className="more"
      onPointerDown={(event) => event.stopPropagation()}
      onClick={(event) => {
        event.currentTarget.closest<HTMLElement>(".sheet")?.focus();
        onUse();
      }}
    >
      {label}
    </button>
  );
}

interface MessageProps {
  readonly box: RefObject<HTMLDivElement | null>;
  readonly editor: Editor;
  readonly state: EditorState;
  readonly guide: Box | null;
  /** The room for the message, from the left edge of its parent. */
  readonly width: number;
}

/**
 * Shows the question or finding beside its music, or with a bar and beat while the drawing is unavailable.
 */
function Message({ box, editor, state, guide, width }: MessageProps) {
  const { problem } = state;
  // The second refusal in the same words is news too, but a screen reader hears only what is new in the page.
  const [latest, setLatest] = useState({ problem, count: 0 });
  if (problem?.kind === "refused" && problem !== latest.problem) setLatest({ problem, count: latest.count + 1 });
  const finding = selectedNote(state)?.diagnostics[0];
  const text = problem?.message ?? finding;
  if (!text) return null;
  const stop = guide ? null : currentStop(state);
  const style: CSSProperties = guide
    ? { left: Math.max(0, Math.min(guide.x - 20, width - 300)), top: guide.y + guide.height + 14 }
    : { position: "sticky", top: 0 };
  return (
    <div
      ref={box}
      className={problem ? "message" : "message finding"}
      role={problem ? "alert" : "status"}
      style={style}
    >
      {stop && (
        <p>
          Bar {stop.number}, beat {stop.beat}
        </p>
      )}
      <p key={latest.count}>{text}</p>
      {problem?.kind === "choose" && (
        <>
          <div className="choices" role="listbox" aria-label={`Ways to play ${pitchText(problem.pitch)}`}>
            {problem.choices.map(({ string, fret }, index) => (
              // biome-ignore lint/a11y/useKeyWithClickEvents: the sheet has the keyboard
              <div
                key={string}
                id={index === problem.picked ? "picked" : undefined}
                role="option"
                tabIndex={-1}
                aria-selected={index === problem.picked}
                onPointerDown={(event) => {
                  event.preventDefault();
                  event.stopPropagation();
                }}
                onClick={() => void editor.perform({ do: "choose", index })}
              >
                String {string}, fret {fret}
              </div>
            ))}
          </div>
          <p className="hint">↑ ↓ and Enter to choose, Escape to cancel</p>
        </>
      )}
      {state.waiting > 0 && (
        <p className="hint">
          {state.waiting === 1 ? "1 more key waits" : `${state.waiting} more keys wait`} for your decision.
        </p>
      )}
    </div>
  );
}
