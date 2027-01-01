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
  type PartView,
  placeAt,
  type Renderer,
  restsAt,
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
  type ReactNode,
  type RefObject,
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { flushSync } from "react-dom";
import type { BarPoint, CaretStop } from "../session/protocol.ts";
import {
  type BarDrawingGate,
  chooserOpen,
  type MeasureContext,
  sameBarTarget,
  scoreDialogOpen,
} from "../workspace/BarMenus.tsx";
import type { DocumentView } from "../workspace/DocumentDesk.ts";
import { containsBar, MeasureSelection } from "../workspace/MeasureSelection.tsx";
import { activeTrack, trackName } from "../workspace/overview.ts";
import {
  editPassageCommand,
  type PassageDrawing,
  passagePlacement,
  samePassageTarget,
} from "../workspace/passage-controls.ts";
import { BeatSelection } from "./BeatSelection.tsx";
import { type BeatRange, writtenBeat } from "./beat-selection.ts";
import type { DynamicGesture } from "./dynamics.ts";
import {
  bendTarget,
  type Click,
  currentBar,
  currentCell,
  currentStop,
  dynamicGesture,
  type Editor,
  type EditorState,
  type Gesture,
  hasRemovableBarDynamic,
  incomingTieGesture,
  isLocalFrettedTechnique,
  isPassageTechnique,
  isTechnique,
  type PassageCommand,
  revisionAtLeast,
  SHEET_WRITES,
  selectedNote,
  techniqueEdit,
  techniqueTarget,
  tieGesture,
  transitionSelection,
} from "./editor.ts";
import { FollowDrawing } from "./FollowDrawing.tsx";
import type { FollowPage } from "./follow.ts";
import { clipScroll, revealOffset, sheetClient } from "./follow-scroll.ts";
import { frettedPartSetup, staffVoices, voiceForStaff } from "./guitar-structure.ts";
import { gestureFor, techniqueShortcut } from "./keys.ts";
import { type FollowInk, Playhead } from "./Playhead.tsx";
import {
  type PrintedSection,
  PrintedSectionButton,
  type PrintedSectionTarget,
  printedSections,
} from "./PrintedSections.tsx";
import { ScoreHeading } from "./ScoreHeading.tsx";
import { sectionDirection } from "./section-navigation.ts";
import { describe, pitchText } from "./words.ts";

const placementOf = ({ session, measures }: ScoreWindow, part: string): string =>
  JSON.stringify([session, part, measures.map(({ measure, number }) => [measure, number])]);

/** Two pages with the same key look the same, wherever the caret is within a track. */
export const drawingOf = (score: ScoreWindow, part: string): string => `${score.revision} ${placementOf(score, part)}`;

/** Render the selected part's staves on the full grid, preserving the Rust-issued entities. */
export function scoreForTrack(score: ScoreWindow, part: PartView): ScoreWindow {
  return score.parts.length === 1 ? score : { ...score, parts: [part] };
}

export type StructurePlacement = (target: EditorState) => boolean;

export type ScoreInputGate = (target: EditorState, gesture: Gesture, noteOnly?: boolean) => boolean;

/** The horizontal place of a caret stop inside of its cell. */
const xOf = (geometry: Geometry, cell: CellBox, within: number): number => cell.x + within * roomOf(geometry, cell);

function inkInSight(mark: Element, { x, y, width, height }: Box): boolean {
  const box = mark.getBoundingClientRect();
  return (
    box.width > 0 && box.height > 0 && box.bottom > y && box.top < y + height && box.right > x && box.left < x + width
  );
}

/** Check visible ink in the active view. The playback notice lets pointer events pass through. */
function passageInSight(outer: HTMLElement, drawing: Element, mark: Element, view: Box): boolean {
  const box = mark.getBoundingClientRect();
  const left = Math.max(box.left, view.x);
  const right = Math.min(box.right, view.x + view.width);
  const top = Math.max(box.top, view.y);
  const bottom = Math.min(box.bottom, view.y + view.height);
  if (left >= right || top >= bottom) return false;
  const notice = outer.querySelector(":scope > .follow-notice > [role='status']:not(:empty)")?.getBoundingClientRect();
  const visible = (x: number, y: number) => {
    if (notice && x >= notice.left && x < notice.right && y >= notice.top && y < notice.bottom) return false;
    const hit = outer.ownerDocument.elementFromPoint(x, y);
    return drawing.contains(hit) || Boolean(hit?.closest("#score-commands"));
  };
  if (visible((left + right) / 2, (top + bottom) / 2)) return true;
  // A range may extend past the edge of a panel, leaving only part of its ink in view.
  if (!mark.classList.contains("beat-selection")) return false;
  const dx = Math.min(1, (right - left) / 2);
  const dy = Math.min(1, (bottom - top) / 2);
  return [left + dx, right - dx].some((x) => visible(x, top + dy) || visible(x, bottom - dy));
}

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
  const width = Math.max(frame.width, own.width + 2 * air);
  let gap = Infinity;
  for (const { box } of numbers) {
    if (box === own) continue;
    gap = Math.min(gap, Math.max(own.x - (box.x + box.width), box.x - (own.x + own.width)));
  }
  // Close in around this label and leave some of the gap for a close neighbor.
  const clearance = gap < (width - own.width) / 2 + air ? Math.max(0, Math.min(air, gap / 2)) : null;
  return onString(lines, string, center, clearance === null ? width : own.width + 2 * clearance);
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

const FOREIGN_INK = Symbol("inactive voice ink");
type SheetClick = Click & { readonly ink?: "note" | "rest" };

function pointedNote(geometry: Geometry, page: EditorState["page"], x: number, y: number) {
  const hit = noteAt(geometry, x, y);
  const home = hit && geometry.cells.find(({ event }) => event === hit.event);
  if (!hit || !home) return null;
  const voice = voiceForStaff(page.score, home.staff, page.voice);
  if (home.voice === voice) return { hit, home, active: true };

  // A genuinely overlapping head in the intended voice remains clickable.
  const cells = geometry.cells.filter(
    (cell) => cell.staff === home.staff && cell.measure === home.measure && cell.voice === voice,
  );
  const events = new Map(cells.map((cell) => [cell.event, cell]));
  const notes = geometry.notes.filter(
    ({ event, view, box }) =>
      view === hit.view &&
      events.has(event) &&
      x >= box.x &&
      x <= box.x + box.width &&
      y >= box.y &&
      y <= box.y + box.height,
  );
  const overlap = noteAt({ ...geometry, notes }, x, y);
  const owner = overlap && events.get(overlap.event);
  return overlap && owner ? { hit: overlap, home: owner, active: true } : { hit, home, active: false };
}

/** Finds what lies under the pointer, in the names of the drawing on the screen. */
function clickAt(
  { layout }: Shown,
  { page }: EditorState,
  x: number,
  y: number,
): SheetClick | typeof FOREIGN_INK | null {
  const { score } = page;
  const { geometry } = layout;
  // A note on ledger lines and a displaced rest can lie outside the ordinary staff lane.
  const target = pointedNote(geometry, page, x, y);
  if (target?.active) {
    const {
      hit,
      home: { staff, measure, onset },
    } = target;
    return {
      score,
      view: hit.view,
      staff,
      measure,
      onset,
      inside: null,
      string: null,
      place: null,
      note: hit.note,
      ink: "note",
    };
  }
  const rests = restsAt(geometry, x, y);
  const rest = rests.find(
    ({ cell, view }) =>
      (!target ||
        (target.home.staff === cell.staff && target.home.measure === cell.measure && target.hit.view === view)) &&
      cell.voice === voiceForStaff(score, cell.staff, page.voice),
  );
  if (rest) {
    const {
      cell: { staff, measure, onset },
      view,
    } = rest;
    const line = geometry.lines.find((line) => line.staff === staff && line.measure === measure && line.view === view);
    return {
      score,
      view,
      staff,
      measure,
      onset,
      inside: null,
      string: line ? stringAt(line, y) : null,
      place: line ? placeAt(line, y) : null,
      note: null,
      ink: "rest",
    };
  }
  if (target || rests.length) return FOREIGN_INK;
  const lines = linesAt(geometry, x, y);
  if (!lines) return null;
  const { staff, measure, view } = lines;
  const cell = cellAt(geometry, staff, voiceForStaff(score, staff, page.voice), measure, x);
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

/** The start and end of a drag need written ink in the currently active voice. */
function beatHit(live: EditorState, hit: SheetClick): boolean {
  if (hit.staff !== live.page.staff || !hit.ink) return false;
  const index = live.page.stops.findIndex(({ measure, onset }) => measure === hit.measure && onset === hit.onset);
  const beat = writtenBeat(live.page, index);
  return beat?.cell.kind === (hit.ink === "rest" ? "rest" : "notes");
}

const at = ({ x, y, width, height }: Box) => ({ left: x, top: y, width, height });

/** A note has at most one box in each view. */
const boxes = (className: string, notes: readonly NoteBox[]) =>
  notes.map(({ note, view, box }) => <div key={`${note} ${view}`} className={className} style={at(box)} />);

interface Props {
  readonly editor: Editor;
  readonly documentView?: DocumentView | undefined;
  readonly focusOnMount?: boolean | undefined;
  readonly state: EditorState;
  readonly scale: number;
  readonly fixedPageWidth: number | null;
  readonly createRenderer: () => Renderer;
  readonly onMeasureContext: (context: MeasureContext) => void;
  readonly drawingGate: RefObject<BarDrawingGate | null>;
  readonly structurePlacement: RefObject<StructurePlacement | null>;
  readonly bendPlacement: RefObject<BendPlacement | null>;
  readonly barContextPlacement: RefObject<BarContextPlacement | null>;
  readonly barContextOpen: boolean;
  readonly onStructureReady: (drawn: EditorState | null, windowVisible: boolean) => void;
  readonly onBendReady: (state: EditorState | null) => void;
  readonly onBarContextReady: (state: EditorState | null) => void;
  readonly passageDrawing: RefObject<PassageDrawing | null>;
  readonly inputGate: RefObject<ScoreInputGate | null>;
  readonly revealHiddenDraft: RefObject<(() => boolean) | null>;
  readonly onDynamicReady: (state: EditorState, attack: boolean, bar: boolean) => void;
  readonly onTieReady: (state: EditorState | null) => void;
  readonly onTransitionReady: (state: EditorState | null) => void;
  readonly onTechniqueReady: (state: EditorState | null) => void;
  readonly onLocalTechniqueReady: (state: EditorState | null) => void;
  readonly onPassageReady: (state: EditorState | null) => void;
  readonly onEditingBlocked: (blocked: boolean) => void;
  readonly onBarActionsBlocked: (blocked: boolean) => void;
  readonly navigationPending: () => boolean;
  readonly navigationVersion: number;
  readonly performInScore: (gesture: Gesture, live: EditorState) => Promise<void>;
  readonly goToBar: (bar: number) => Promise<void>;
  readonly sectionBlocked: boolean;
  readonly onEditSection: (printed: PrintedSectionTarget) => void;
  readonly tuneElectric?: ReactNode;
}

export type BendPlacement = (state: EditorState, requireUncovered: boolean) => boolean;
export type BarContextPlacement = (state: EditorState, requireUncovered: boolean) => boolean;

interface ScrollPlace {
  readonly left: number;
  readonly top: number;
}

const scrollPlace = (element: HTMLElement): ScrollPlace => ({ left: element.scrollLeft, top: element.scrollTop });
const onHeading = (target: EventTarget | null) => target instanceof Element && target.closest(".score-heading");
const onPrintedSection = (target: EventTarget | null) =>
  target instanceof Element && target.closest(".printed-section");

const navigates = (gesture: Gesture): boolean =>
  gesture.do === "time" ||
  gesture.do === "bar" ||
  gesture.do === "edge" ||
  gesture.do === "goto" ||
  gesture.do === "line" ||
  gesture.do === "view";

interface Installed {
  readonly request: LayoutRequest;
  readonly shown: Shown;
  readonly sections: readonly PrintedSection[];
  readonly placement: { readonly key: string };
}

/** The sheet: the drawing, the marks on it, the keyboard and the pointer. */
export function Score({
  editor,
  documentView,
  focusOnMount = true,
  state,
  scale,
  fixedPageWidth,
  createRenderer,
  onMeasureContext,
  drawingGate,
  structurePlacement,
  bendPlacement,
  barContextPlacement,
  barContextOpen,
  onStructureReady,
  onBendReady,
  onBarContextReady,
  passageDrawing,
  inputGate,
  revealHiddenDraft,
  onDynamicReady,
  onTieReady,
  onTransitionReady,
  onTechniqueReady,
  onLocalTechniqueReady,
  onPassageReady,
  onEditingBlocked,
  onBarActionsBlocked,
  navigationPending,
  navigationVersion,
  performInScore,
  goToBar,
  sectionBlocked,
  onEditSection,
  tuneElectric,
}: Props) {
  const sheet = useRef<HTMLDivElement>(null);
  const editable = useRef<HTMLDivElement>(null);
  const host = useRef<HTMLDivElement>(null);
  const around = useRef<HTMLDivElement>(null);
  const caret = useRef<HTMLDivElement>(null);
  const beatFocus = useRef<HTMLDivElement>(null);
  const message = useRef<HTMLDivElement>(null);
  const contextTicket = useRef(0);
  const admittedKeys = useRef(new Set<string>());
  const temporaryFocus = useRef<HTMLElement | null>(null);
  const sectionAvailable = useSyncExternalStore(editor.subscribeTextEditAvailability, editor.sectionAvailable);
  const sectionGate = useRef<
    ((from: Shown, section: PrintedSection, target: EditorState, button: HTMLButtonElement) => boolean) | null
  >(null);
  const follow = useSyncExternalStore(editor.subscribeFollow, editor.follow);
  const previousOwner = useRef(follow?.owner);
  const pausedRef = useRef<{ page: FollowPage; ticket: ReturnType<Editor["follow"]> } | null>(null);
  const [paused, setPaused] = useState<typeof pausedRef.current>(null);
  const parked = paused?.ticket === follow ? paused.page : null;
  const playbackPage = follow?.page ?? parked;
  const away = playbackPage !== null;
  const saved = useRef<{
    owner: number;
    shown: Shown | null;
    width: number;
    viewportWidth: number;
    height: number;
    focus: BeatRange["focus"] | null;
    at: ScrollPlace;
  } | null>(null);
  const moved = useRef<ScrollPlace | null>(null);
  const restore = useRef(documentView?.scroll ?? null);
  const browse = useRef<{
    shown: Shown | null;
    caretX: number;
    caretY: number;
    focus: BeatRange["focus"] | null;
  } | null>(null);
  const blockClick = useRef(false);
  const heldPointer = useRef<number | null>(null);
  const passageDrag = useRef<{
    readonly pointer: number;
    readonly shown: Shown;
    readonly basis: EditorState;
    readonly anchor: Click;
    readonly x: number;
    readonly y: number;
    moved: boolean;
  } | null>(null);
  useLayoutEffect(() => () => editor.setRestoreSheetPointer(false), [editor]);
  const retireBeatDrag = useCallback(() => {
    if (!passageDrag.current) return;
    passageDrag.current = null;
    blockClick.current = true;
  }, []);
  useLayoutEffect(() => {
    const stop = editor.subscribeBeatAvailability(() => {
      // Availability can change without retiring the drawing or resolving a moved pointer.
      if (!passageDrag.current?.moved) retireBeatDrag();
    });
    return () => {
      stop();
      retireBeatDrag();
      editor.cancelBeatExtension();
    };
  }, [editor, retireBeatDrag]);

  const [stage, setStage] = useState<Stage | null>(null);
  const [installed, setInstalled] = useState<Installed | null>(null);
  const [width, setWidth] = useState(0);
  const [viewportWidth, setViewportWidth] = useState(0);
  const [height, setHeight] = useState(0);
  const [failure, setFailure] = useState<string | null>(null);
  const [barWait, setBarWait] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const { score } = state.page;
  const { part, index } = activeTrack(state);
  const key = placementOf(score, part.part);
  // Returning to a track or bar window starts a new presentation, even at the same revision.
  const placement = useMemo(() => ({ key }), [key]);
  const drawing = drawingOf(score, part.part);
  const { staff, voice } = state.page;
  const slots = staffVoices(part.staves.find((candidate) => candidate.staff === staff));
  const focusVoice = frettedPartSetup(part) && slots.length > 1 && slots.includes(voice) ? voice : undefined;
  const focusStaff = focusVoice === undefined ? undefined : staff;
  // biome-ignore lint/correctness/useExhaustiveDependencies: layout follows the drawing, its accepted voice and a retry
  const request = useMemo<LayoutRequest>(
    () => ({
      score: scoreForTrack(score, part),
      width,
      scale,
      ...(focusStaff !== undefined &&
        focusVoice !== undefined && { voiceFocus: { staff: focusStaff, voice: focusVoice } }),
    }),
    [drawing, width, scale, attempt, focusStaff, focusVoice],
  );
  const room = Math.min(width, viewportWidth);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the sheet keeps its first renderer
  useLayoutEffect(() => {
    const [outer, viewport, inner] = [sheet.current, editable.current, host.current];
    if (!outer || !viewport || !inner) return;
    const created = new Stage(inner, createRenderer());
    setStage(created);
    const observer = new ResizeObserver(() => {
      setWidth(inner.clientWidth);
      setViewportWidth(viewport.clientWidth);
      setHeight(outer.clientHeight);
    });
    observer.observe(outer);
    observer.observe(inner);
    if (focusOnMount || (documentView && document.activeElement === document.body)) {
      outer.focus({ preventScroll: true });
    }
    return () => {
      if (documentView && !restore.current) documentView.scroll = saved.current?.at ?? scrollPlace(outer);
      observer.disconnect();
      created.dispose();
    };
  }, []);

  useLayoutEffect(() => {
    // Zoom, resize and retries can retire the layout without changing the score.
    contextTicket.current += 1;
    // At fixed zoom, CSS can size the paper before the observer reports the new width.
    if (!stage || request.width === 0 || host.current?.clientWidth !== request.width) return;
    let active = true;
    stage.show(request).then(
      (result) => {
        // A layout that came too late says nothing about the newest one.
        const inner = host.current;
        if (!active || !result || stage.shown !== result || !inner) return;
        const sections = printedSections(inner, result);
        // The marks move in the same frame as the drawing.
        flushSync(() => {
          setInstalled({ request, shown: result, sections, placement });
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
  }, [stage, request, placement]);

  useLayoutEffect(() => {
    const forget = (event: globalThis.KeyboardEvent) => {
      if (event.type === "keyup" || !event.repeat || event.target !== sheet.current) {
        admittedKeys.current.delete(event.code || event.key);
      }
    };
    const focus = (event: FocusEvent) => {
      const target = event.target;
      if (target !== sheet.current) {
        admittedKeys.current.clear();
        retireBeatDrag();
      }
      temporaryFocus.current =
        target instanceof HTMLElement && target.hasAttribute("data-score-temporary") && sheet.current?.contains(target)
          ? target
          : null;
    };
    const outside = (event: globalThis.PointerEvent) => {
      if (!event.defaultPrevented && (!(event.target instanceof Node) || !sheet.current?.contains(event.target))) {
        temporaryFocus.current = null;
        retireBeatDrag();
      }
    };
    window.addEventListener("blur", retireBeatDrag);
    document.addEventListener("visibilitychange", retireBeatDrag);
    window.addEventListener("keydown", forget, true);
    window.addEventListener("keyup", forget, true);
    document.addEventListener("focusin", focus, true);
    document.addEventListener("pointerdown", outside);
    return () => {
      window.removeEventListener("blur", retireBeatDrag);
      document.removeEventListener("visibilitychange", retireBeatDrag);
      window.removeEventListener("keydown", forget, true);
      window.removeEventListener("keyup", forget, true);
      document.removeEventListener("focusin", focus, true);
      document.removeEventListener("pointerdown", outside);
    };
  }, [retireBeatDrag]);

  useLayoutEffect(() => {
    const control = temporaryFocus.current;
    if (!control || (control.isConnected && !control.closest("[inert]"))) return;
    temporaryFocus.current = null;
    const active = document.activeElement;
    if (document.hasFocus() && (active === control || active === document.body)) {
      sheet.current?.focus({ preventScroll: true });
    }
  });

  // Stage owns the pixels. A completion can only supply marks while its drawing is still on the page.
  const painted = installed?.placement === placement && stage?.shown === installed.shown ? installed : null;
  const shown = painted?.shown ?? null;
  const current = painted?.request === request ? shown : null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: retire when visibility or installed ink changes
  useLayoutEffect(retireBeatDrag, [retireBeatDrag, away, current]);
  // A note redraw inside the same placement keeps its last caret and selection until the new ink arrives.
  const [settled, setSettled] = useState(state);
  if (current && settled !== state) setSettled(state);
  const marked = current ? state : settled;
  // Once a lane read is accepted, the previous lane's ink and marks wait offscreen
  // until Stage installs the matching request. Same-lane redraws keep their prior view.
  const paintedFocus = painted?.request.voiceFocus;
  const showInk = shown && paintedFocus?.staff === focusStaff && paintedFocus?.voice === focusVoice;
  const marks = shown && marksOf(shown.layout.geometry, marked, room);
  const markedVoice = frettedPartSetup(activeTrack(marked).part) ? marked.page.voice : undefined;
  const typed = current ? state.typed : "";
  const music = current && marks;
  const question = state.problem !== null && state.problem.kind !== "refused";
  const showSeparateMessage = !music && (question || failure !== null);

  const caretVisible = useCallback(() => {
    const outer = sheet.current;
    const mark = caret.current;
    if (!outer || !mark) return false;
    const client = sheetClient(outer);
    const box = mark.getBoundingClientRect();
    return (
      box.width > 0 &&
      box.height > 0 &&
      box.left >= client.x - 1 &&
      box.right <= client.x + client.width + 1 &&
      box.top >= client.y - 1 &&
      box.bottom <= client.y + client.height + 1
    );
  }, []);

  const targetHidden = useCallback(() => {
    const liveFollow = editor.follow();
    if (away || liveFollow?.page) return true;
    return liveFollow !== null && (!current || !caretVisible());
  }, [editor, away, current, caretVisible]);

  const barTargetHidden = useCallback(
    (target: EditorState) => {
      const liveFollow = editor.follow();
      if (away || liveFollow?.page) return true;
      if (!liveFollow) return false;
      const { range } = target;
      if (range?.kind !== "bars") return targetHidden();
      const outer = sheet.current;
      const inner = host.current;
      if (!outer || !inner || !current || stage?.shown !== current || inner.clientWidth !== request.width) return true;
      const visible = sheetClient(outer);
      const origin = inner.getBoundingClientRect();
      const selected = new Set(
        current.score.measures.filter(({ number }) => containsBar(range, number)).map(({ measure }) => measure),
      );
      return !current.layout.geometry.lines.some(
        ({ staff, measure, left, right, top, count, gap }) =>
          staff === target.page.staff &&
          selected.has(measure) &&
          origin.left + right > visible.x &&
          origin.left + left < visible.x + visible.width &&
          origin.top + top + (count - 0.5) * gap > visible.y &&
          origin.top + top - gap / 2 < visible.y + visible.height,
      );
    },
    [away, current, editor, request.width, stage, targetHidden],
  );

  const [editingBlocked, setEditingBlocked] = useState(false);
  const syncEditing = useCallback(() => {
    const blocked = targetHidden();
    setEditingBlocked(blocked);
    onEditingBlocked(blocked);
    onBarActionsBlocked(barTargetHidden(state));
  }, [targetHidden, onEditingBlocked, onBarActionsBlocked, barTargetHidden, state]);

  const acknowledgesDrawing = useCallback(
    (target: EditorState) =>
      !away &&
      target.page.staff === state.page.staff &&
      target.page.voice === state.page.voice &&
      !editor.follow()?.page &&
      current !== null &&
      stage?.shown === current &&
      host.current?.clientWidth === request.width &&
      drawingOf(target.page.score, activeTrack(target).part.part) === drawing,
    [away, current, drawing, editor, request.width, stage, state.page.staff, state.page.voice],
  );

  const toneInk = useCallback(
    (
      target: EditorState,
      selected: string,
      position: Pick<CaretStop, "measure" | "cell" | "event"> = currentStop(target),
      drawingView = target.view,
    ) => {
      if (!current || !acknowledgesDrawing(target) || targetHidden()) return undefined;
      const { measure, cell, event } = position;
      const { cells, notes } = current.layout.geometry;
      const visibleNote = notes.find(
        ({ note, view, event: home, box }) =>
          note === selected && view === drawingView && home === event && box.width > 0 && box.height > 0,
      );
      if (
        !visibleNote ||
        !cells.some(
          (box) =>
            box.staff === target.page.staff &&
            box.voice === target.page.voice &&
            box.measure === measure &&
            box.index === cell &&
            box.event === visibleNote.event,
        )
      )
        return undefined;
      return visibleNote.box;
    },
    [acknowledgesDrawing, current, targetHidden],
  );

  const writtenPositionVisible = useCallback(
    (
      target: EditorState,
      note: DynamicGesture["note"],
      requireUncovered = false,
      position?: Pick<CaretStop, "measure" | "cell" | "event">,
      drawingView = target.view,
    ) => {
      const outer = sheet.current;
      const inner = host.current;
      if (!outer || !inner || !current || targetHidden() || !acknowledgesDrawing(target)) return false;
      const client = sheetClient(outer);
      const origin = inner.getBoundingClientRect();
      const visible = (box: Box) => {
        const left = Math.max(origin.x + box.x, client.x);
        const right = Math.min(origin.x + box.x + box.width, client.x + client.width);
        const top = Math.max(origin.y + box.y, client.y);
        const bottom = Math.min(origin.y + box.y + box.height, client.y + client.height);
        const inView = left < right && top < bottom;
        if (!inView || !requireUncovered) return inView;
        const x = (left + right) / 2;
        const y = (top + bottom) / 2;
        if (!inner.contains(outer.ownerDocument.elementFromPoint(x, y))) return false;
        // The opaque status lets pointer events pass through to the drawing.
        const statusBox = outer
          .querySelector(":scope > .follow-notice > [role='status']:not(:empty)")
          ?.getBoundingClientRect();
        return !statusBox || x < statusBox.left || x >= statusBox.right || y < statusBox.top || y >= statusBox.bottom;
      };
      if (note !== null) {
        const ink = toneInk(target, note, position, drawingView);
        return ink !== undefined && visible(ink);
      }
      const { measure } = currentStop(target);
      return current.layout.geometry.lines.some(
        ({ staff, measure: own, left, right, top, count, gap }) =>
          staff === target.page.staff &&
          own === measure &&
          visible({ x: left, y: top - gap / 2, width: right - left, height: count * gap }),
      );
    },
    [acknowledgesDrawing, current, targetHidden, toneInk],
  );

  const transitionPlaced = useCallback(
    (target: EditorState, { from, to, target: anchor }: NonNullable<ReturnType<typeof transitionSelection>>) =>
      !navigationPending() &&
      writtenPositionVisible(target, from, true) &&
      (!anchor || writtenPositionVisible(target, to, true, anchor)) &&
      (["staff", "tab"] as const).every(
        (view) => toneInk(target, from, undefined, view) && (!anchor || toneInk(target, to, anchor, view)),
      ),
    [navigationPending, toneInk, writtenPositionVisible],
  );

  const bendPlaced = useCallback<BendPlacement>(
    (target, requireUncovered) => {
      const tone = bendTarget(target);
      return (
        target === editor.state() &&
        tone !== null &&
        !navigationPending() &&
        heldPointer.current === null &&
        passageDrag.current === null &&
        document.visibilityState === "visible" &&
        Boolean(sheet.current?.isConnected && !sheet.current.closest("[inert]")) &&
        (["staff", "tab"] as const).every((view) =>
          writtenPositionVisible(target, tone.note, requireUncovered, undefined, view),
        )
      );
    },
    [editor, navigationPending, writtenPositionVisible],
  );
  useLayoutEffect(() => {
    bendPlacement.current = bendPlaced;
    return () => {
      bendPlacement.current = null;
    };
  }, [bendPlacement, bendPlaced]);

  const syncBend = useCallback(() => {
    onBendReady(bendPlaced(state, false) ? state : null);
  }, [bendPlaced, onBendReady, state]);

  const localTechniquePlaced = useCallback(
    (target: EditorState, note: string) =>
      target === editor.state() &&
      !navigationPending() &&
      !sheet.current?.closest("[inert]") &&
      writtenPositionVisible(target, note, true),
    [editor, navigationPending, writtenPositionVisible],
  );

  const syncWrittenTools = useCallback(() => {
    const attack = dynamicGesture(state, "mf");
    onDynamicReady(
      state,
      attack !== null && writtenPositionVisible(state, attack.note),
      hasRemovableBarDynamic(state) && writtenPositionVisible(state, null),
    );
    const tie = tieGesture(state) ?? incomingTieGesture(state);
    onTieReady(tie && writtenPositionVisible(state, tie.edit[tie.endpoint]) ? state : null);
    const transition = transitionSelection(state);
    onTransitionReady(transition && transitionPlaced(state, transition) ? state : null);
    const technique = techniqueTarget(state);
    onLocalTechniqueReady(technique && localTechniquePlaced(state, technique.note) ? state : null);
    syncBend();
  }, [
    writtenPositionVisible,
    onDynamicReady,
    onTieReady,
    onTransitionReady,
    onLocalTechniqueReady,
    localTechniquePlaced,
    state,
    transitionPlaced,
    syncBend,
  ]);

  const readyForInput = useCallback<ScoreInputGate>(
    (target, gesture, noteOnly) => {
      // A passage can extend beyond its anchor while its editing page is still current.
      if (gesture.do === "extendBeats" && target.range?.kind === "beats")
        return !navigationPending() && acknowledgesDrawing(target);
      if (targetHidden()) return navigates(gesture) && !target.typed && !question && !navigationPending();
      if (gesture.do === "undo" || gesture.do === "redo" || gesture.do === "cancel") return true;
      if (noteOnly && (marked.range || target.range)) return false;
      if (SHEET_WRITES.has(gesture.do) && target.page.voice !== marked.page.voice && !acknowledgesDrawing(target))
        return false;
      if (SHEET_WRITES.has(gesture.do) && (marked.range?.kind === "beats" || editor.beatCommandsBlocked()))
        return false;
      if (gesture.do === "extendBeats") return !navigationPending() && acknowledgesDrawing(target);
      if (isTechnique(gesture)) {
        return gesture.do === "setArticulation" && isLocalFrettedTechnique(gesture.articulation)
          ? localTechniquePlaced(target, gesture.note)
          : !navigationPending() && !!toneInk(target, gesture.note);
      }
      if (gesture.do === "dynamic") return !navigationPending() && writtenPositionVisible(target, gesture.note);
      if (gesture.do === "tie") {
        return (
          target === marked && !navigationPending() && writtenPositionVisible(target, gesture.edit[gesture.endpoint])
        );
      }
      if (gesture.do === "transition") {
        const pair = target === marked && transitionSelection(target);
        return (
          !!pair && pair.from === gesture.edit.from && pair.to === gesture.edit.to && transitionPlaced(target, pair)
        );
      }
      const problem = target.problem;
      if (
        problem &&
        problem.kind !== "refused" &&
        (gesture.do === "confirm" || (problem.kind === "choose" && (gesture.do === "choose" || gesture.do === "line")))
      )
        return true;
      return Boolean(
        !navigationPending() &&
          shown &&
          stage?.shown === shown &&
          (!SHEET_WRITES.has(gesture.do) ||
            target.noteInputRevision === undefined ||
            revisionAtLeast(shown.score.revision, target.noteInputRevision)) &&
          placementOf(target.page.score, activeTrack(target).part.part) === key,
      );
    },
    [
      acknowledgesDrawing,
      editor,
      key,
      localTechniquePlaced,
      toneInk,
      marked,
      navigationPending,
      question,
      shown,
      stage,
      targetHidden,
      writtenPositionVisible,
      transitionPlaced,
    ],
  );
  useLayoutEffect(() => {
    inputGate.current = readyForInput;
    return () => {
      inputGate.current = null;
    };
  }, [inputGate, readyForInput]);

  useLayoutEffect(() => {
    const target = techniqueTarget(state);
    onTechniqueReady(target && !editingBlocked && toneInk(state, target.note) ? state : null);
  }, [toneInk, onTechniqueReady, state, editingBlocked]);

  const drawingAccepts = useCallback(
    (target: EditorState) => !navigationPending() && acknowledgesDrawing(target),
    [acknowledgesDrawing, navigationPending],
  );

  const structureIsDrawn = useCallback<StructurePlacement>(
    (target) => {
      const outer = sheet.current;
      return (
        target === state &&
        target === editor.state() &&
        Boolean(outer?.isConnected && !outer.closest("[inert]") && outer.getClientRects().length) &&
        heldPointer.current === null &&
        passageDrag.current === null &&
        acknowledgesDrawing(target) &&
        caretVisible()
      );
    },
    [state, editor, acknowledgesDrawing, caretVisible],
  );
  const structureIsVisible = useCallback<StructurePlacement>(
    (target) => document.visibilityState === "visible" && structureIsDrawn(target),
    [structureIsDrawn],
  );
  const barContextPlaced = useCallback<BarContextPlacement>(
    (target, requireUncovered) => {
      const outer = sheet.current;
      const drawing = host.current?.firstElementChild;
      const mark = caret.current;
      // The caret is on the drawn bar, staff, voice and input view. The chooser covers it only after opening.
      return (
        !failure &&
        !navigationPending() &&
        !!outer &&
        !!drawing &&
        !!mark &&
        structureIsVisible(target) &&
        (!requireUncovered || passageInSight(outer, drawing, mark, sheetClient(outer)))
      );
    },
    [failure, navigationPending, structureIsVisible],
  );
  const syncStructure = useCallback(() => {
    onStructureReady(structureIsDrawn(state) ? state : null, document.visibilityState === "visible");
    onBarContextReady(barContextPlaced(state, !barContextOpen) ? state : null);
  }, [barContextOpen, barContextPlaced, onBarContextReady, onStructureReady, structureIsDrawn, state]);

  useLayoutEffect(() => {
    barContextPlacement.current = barContextPlaced;
    return () => {
      barContextPlacement.current = null;
    };
  }, [barContextPlacement, barContextPlaced]);

  useLayoutEffect(() => {
    structurePlacement.current = (target) => !navigationPending() && structureIsVisible(target);
    return () => {
      structurePlacement.current = null;
    };
  }, [navigationPending, structureIsVisible, structurePlacement]);

  useLayoutEffect(() => {
    const released = (event: globalThis.PointerEvent) => {
      if (event.pointerId !== heldPointer.current) return;
      clear();
    };
    const clear = () => {
      heldPointer.current = null;
      editor.setRestoreSheetPointer(false);
      syncStructure();
      syncBend();
    };
    window.addEventListener("pointerup", released);
    window.addEventListener("pointercancel", released);
    window.addEventListener("blur", clear);
    document.addEventListener("visibilitychange", clear);
    return () => {
      window.removeEventListener("pointerup", released);
      window.removeEventListener("pointercancel", released);
      window.removeEventListener("blur", clear);
      document.removeEventListener("visibilitychange", clear);
    };
  }, [editor, syncStructure, syncBend]);

  const readyForPassage = useCallback(
    (target: EditorState) => {
      const outer = sheet.current;
      const ink = host.current?.firstElementChild;
      if (
        !outer?.isConnected ||
        !ink ||
        outer.closest("[inert]") ||
        passageDrag.current?.moved ||
        target !== editor.state() ||
        !drawingAccepts(target) ||
        !samePassageTarget(marked, target)
      ) {
        return false;
      }
      const visible = sheetClient(outer);
      if (target.range?.kind === "beats") {
        return Array.from(outer.querySelectorAll(`.beat-selection[data-view="${target.view}"]`)).some((mark) =>
          passageInSight(outer, ink, mark, visible),
        );
      }
      return (
        target.range?.kind !== "bars" && caret.current !== null && passageInSight(outer, ink, caret.current, visible)
      );
    },
    [drawingAccepts, editor, marked],
  );
  useLayoutEffect(() => {
    const outer = sheet.current;
    if (!outer) return;
    passageDrawing.current = { editor, sheet: outer, ready: readyForPassage };
    return () => {
      passageDrawing.current = null;
    };
  }, [editor, passageDrawing, readyForPassage]);

  const syncPassage = useCallback(() => {
    onPassageReady(readyForPassage(state) ? state : null);
  }, [onPassageReady, readyForPassage, state]);

  const sectionsDisabled = !current || failure !== null || sectionBlocked || editingBlocked || !sectionAvailable;
  useLayoutEffect(() => {
    sectionGate.current = (from, section, target, button) => {
      const outer = sheet.current;
      const head = target.page.score.measures[section.index];
      if (
        sectionsDisabled ||
        !outer ||
        target !== editor.state() ||
        !editor.sectionAvailable() ||
        !drawingAccepts(target) ||
        targetHidden() ||
        current !== from ||
        !host.current?.contains(section.ink) ||
        !outer.contains(button) ||
        button.closest("[inert]") ||
        head?.measure !== section.at.measure ||
        head.number !== section.at.number ||
        head.section !== section.label
      )
        return false;

      const client = sheetClient(outer);
      const ink = button.getBoundingClientRect();
      return (
        ink.right > client.x &&
        ink.left < client.x + client.width &&
        ink.bottom > client.y &&
        ink.top < client.y + client.height
      );
    };
    return () => {
      sectionGate.current = null;
    };
  }, [sectionsDisabled, editor, current, drawingAccepts, targetHidden]);

  useLayoutEffect(
    () =>
      editor.bindDraftVisibility((target) => {
        if (!acknowledgesDrawing(target) || !caretVisible()) return false;
        const stop = currentStop(target);
        const painted = currentStop(marked);
        return (
          target.page.staff === marked.page.staff &&
          target.page.voice === marked.page.voice &&
          target.view === marked.view &&
          target.string === marked.string &&
          target.place === marked.place &&
          target.selected === marked.selected &&
          stop.measure === painted.measure &&
          stop.onset === painted.onset
        );
      }),
    [editor, acknowledgesDrawing, caretVisible, marked],
  );

  // Keyboard and toolbar operations act on the acknowledged caret or at least one visible bar of a deliberate range.
  const readyForBars = useCallback<BarDrawingGate>(
    (target) => {
      if (!target || barTargetHidden(target)) return false;
      const ready = drawingAccepts(target) && Boolean(sameBarTarget(state, target));
      if (!ready) setBarWait(true);
      return ready;
    },
    [barTargetHidden, drawingAccepts, state],
  );

  useLayoutEffect(() => {
    drawingGate.current = readyForBars;
    return () => {
      drawingGate.current = null;
    };
  }, [drawingGate, readyForBars]);

  const rememberEditing = () => {
    const outer = sheet.current;
    const viewport = editable.current;
    if (!outer || !viewport || !follow?.enabled || saved.current) return;
    saved.current = {
      owner: follow.owner,
      shown,
      width,
      viewportWidth: viewport.clientWidth,
      height: outer.clientHeight,
      focus,
      at: scrollPlace(outer),
    };
  };

  function showCaret() {
    if (state.range?.kind === "beats" && beatFocus.current) {
      beatFocus.current.scrollIntoView({ block: "nearest", inline: "nearest" });
      return;
    }
    // The caret wins when there is too little space, unless a decision needs an answer.
    const last = state.problem || showSeparateMessage ? [caret, message] : [message, caret];
    for (const mark of [around, ...last]) mark.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  const { x: caretX, y: caretY } = marks?.caret ?? { x: 0, y: 0 };
  const focus = marked.range?.kind === "beats" ? marked.range.focus : null;
  const keepBrowsing = () => {
    browse.current = { shown, caretX, caretY, focus };
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: reshow the caret when its ink, viewport or message changed
  useLayoutEffect(() => {
    const outer = sheet.current;
    const previous = saved.current;
    const position = restore.current;
    if (position && outer && current && height > 0) {
      clipScroll(outer, position.left, position.top);
      restore.current = null;
      keepBrowsing();
      syncEditing();
      return;
    }
    const manual = browse.current;
    const owner = follow?.owner ?? previousOwner.current;
    const revealDraft = previousOwner.current !== undefined && !follow && !!state.typed && !caretVisible();
    previousOwner.current = follow?.owner;
    const stillBrowsing =
      manual?.shown === shown && manual.caretX === caretX && manual.caretY === caretY && manual.focus === focus;
    if (paused && paused.ticket !== follow) {
      pausedRef.current = null;
      setPaused(null);
    }
    if (follow?.enabled && previous && previous.owner !== follow.owner) saved.current = null;
    if (!away && (!follow?.enabled || (previous && previous.owner !== follow.owner))) {
      saved.current = null;
      if (revealDraft) {
        browse.current = null;
        showCaret();
      } else if (!stillBrowsing) {
        // The editable viewport is back in the DOM before ResizeObserver reports its height.
        if (
          previous &&
          outer &&
          previous.owner === owner &&
          current &&
          previous.shown === current &&
          previous.width === host.current?.clientWidth &&
          previous.viewportWidth === editable.current?.clientWidth &&
          previous.height === outer.clientHeight
        ) {
          clipScroll(outer, previous.at.left, previous.at.top);
          const keepViewport = focus ? previous.focus === focus : state.typed ? caretVisible() : caretInSight();
          if (!keepViewport) showCaret();
        } else {
          showCaret();
        }
      }
    }
    if (!stillBrowsing || follow?.enabled) browse.current = null;
    if (follow?.enabled && outer) {
      rememberEditing();
      // Hiding one drawing can clamp the scroll position before a scroll event is delivered.
      moved.current = scrollPlace(outer);
    }
    syncEditing();
  }, [
    caretX,
    caretY,
    shown,
    width,
    room,
    height,
    state.problem,
    state.waiting,
    focus,
    state.range,
    showSeparateMessage,
    follow,
    away,
    paused,
  ]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: geometry and navigation can settle without changing the drawing
  useLayoutEffect(() => {
    syncWrittenTools();
    syncPassage();
    syncStructure();
  }, [height, room, navigationVersion, syncWrittenTools, syncPassage, syncStructure]);

  function caretInSight() {
    const mark = caret.current;
    const outer = sheet.current;
    if (!mark || !outer) return false;
    return inkInSight(mark, sheetClient(outer));
  }

  function reveal(ink: FollowInk, origin: HTMLElement) {
    const outer = sheet.current;
    const liveFollow = editor.follow();
    if (!outer || !follow?.enabled || liveFollow?.owner !== follow.owner || !liveFollow.enabled || navigationPending())
      return;
    if (saved.current && saved.current.owner !== follow.owner) return;
    rememberEditing();
    const client = sheetClient(outer);
    const at = origin.getBoundingClientRect();
    const horizontal = ink.system.width <= client.width ? ink.system : ink.bar;
    const x = revealOffset(
      at.left + horizontal.x,
      at.left + horizontal.x + horizontal.width,
      client.x,
      client.width,
      ink.x === undefined ? undefined : at.left + ink.x,
    );
    const top = at.top + ink.bar.y;
    const bottom = top + ink.bar.height;
    const y =
      ink.bar.height > client.height && state.view === "tab"
        ? bottom - client.y - client.height
        : revealOffset(top, bottom, client.y, client.height);
    if (x || y) {
      clipScroll(outer, outer.scrollLeft + x, outer.scrollTop + y);
      moved.current = scrollPlace(outer);
      syncEditing();
    }
  }

  function takeOverScroll() {
    if (!follow?.enabled || editor.follow() !== follow) return;
    if (!away) keepBrowsing();
    editor.setFollowing(false);
    if (playbackPage?.score && sheet.current?.querySelector(".playback-drawing > div")) {
      const reading = { page: playbackPage, ticket: editor.follow() };
      pausedRef.current = reading;
      setPaused(reading);
    }
  }

  function returnToEditing(focus = false) {
    editor.setFollowing(false);
    pausedRef.current = null;
    setPaused(null);
    browse.current = null;
    if (focus) sheet.current?.focus({ preventScroll: true });
    if (!away && !saved.current) showCaret();
  }

  useLayoutEffect(() => {
    revealHiddenDraft.current = () => {
      if (!editor.state()?.typed || !targetHidden()) return false;
      returnToEditing(true);
      return true;
    };
    return () => {
      revealHiddenDraft.current = null;
    };
  });

  const isPlaybackPage = useCallback(
    (page: FollowPage) =>
      !navigationPending() &&
      (editor.follow()?.page === page ||
        (editor.follow() === pausedRef.current?.ticket && pausedRef.current?.page === page)),
    [editor, navigationPending],
  );

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget || event.nativeEvent.isComposing || event.key === "Process") return;
    const direction = sectionDirection(event);
    const gesture = gestureFor({ ...event, repeat: false });
    const technique = techniqueShortcut(event);
    const context = event.key === "ContextMenu" || (event.shiftKey && event.key === "F10");
    const space = event.key === " " && !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey;
    const drag = passageDrag.current;
    if (drag && (gesture || technique || direction || context)) {
      if (drag.moved && gesture?.do !== "cancel") {
        event.preventDefault();
        return;
      }
      if (!event.repeat) retireBeatDrag();
    }
    contextTicket.current += 1;
    const live = editor.state();
    const beatProtected =
      marked.range?.kind === "beats" || state.range?.kind === "beats" || editor.beatCommandsBlocked();
    const runPassage = (command: PassageCommand) => {
      if (event.defaultPrevented) return;
      event.preventDefault();
      if (
        !live ||
        event.repeat ||
        event.currentTarget.ownerDocument.activeElement !== event.currentTarget ||
        scoreDialogOpen(editor, live)
      ) {
        return;
      }
      const onSheet = passagePlacement(passageDrawing, editor, live);
      const placed = (target: EditorState) => {
        if (!onSheet(target)) return false;
        if (command !== "setPalmMute" || target.range) return true;
        // A free string can address the chord, but an obscured tone cannot authorize a mark.
        const cell = currentCell(target);
        if (cell.kind !== "notes") return false;
        return target.selected
          ? writtenPositionVisible(target, target.selected, true)
          : cell.notes.some(({ note }) => writtenPositionVisible(target, note, true));
      };
      if (placed(live)) void editor.passage(command, placed);
    };
    if (direction) {
      event.preventDefault();
      if (live && live === state && !event.repeat && !targetHidden() && readyForBars(live)) {
        void editor.jumpSection(live, direction);
      }
      return;
    }
    if (context && !event.repeat && current) {
      event.preventDefault();
      if (beatProtected || targetHidden()) return;
      const position = caret.current?.getBoundingClientRect();
      if (position) {
        openMeasureContext(currentStop(state), score, event.currentTarget, position.left, position.bottom);
      }
      return;
    }
    if (gesture?.do === "toggleTie") {
      event.preventDefault();
      if (event.repeat || !live || beatProtected) return;
      const tie = tieGesture(live);
      if (tie && readyForInput(live, tie)) void performInScore(tie, live);
      return;
    }
    if (technique) {
      if (technique === "setPalmMute" || live?.range?.kind === "beats") {
        if (isPassageTechnique(technique)) runPassage(technique);
        return;
      }
      if (beatProtected) event.preventDefault();
      if (!live || beatProtected) return;
      const edit = techniqueEdit(live, technique);
      if (!edit || !editor.canSetTechnique(edit)) return;
      const outer = event.currentTarget;
      const placed = (target: EditorState) =>
        sheet.current === outer &&
        outer.ownerDocument.activeElement === outer &&
        inputGate.current === readyForInput &&
        !chooserOpen(editor, target) &&
        readyForInput(target, edit) &&
        writtenPositionVisible(target, edit.note, true);
      if (!placed(live)) return;
      event.preventDefault();
      void editor.perform(edit, live.page.score, placed);
      return;
    }
    if (gesture) {
      if (beatProtected && event.shiftKey && (gesture.do === "delete" || gesture.do === "eraseDigit")) {
        event.preventDefault();
        return;
      }
      const command =
        live &&
        (gesture.do === "bars" && !event.shiftKey
          ? editPassageCommand(live, gesture.command, editor.hasPassageClipboard())
          : (gesture.do === "delete" || gesture.do === "eraseDigit") && live.range?.kind === "beats"
            ? "clear"
            : null);
      if (command) {
        runPassage(command);
        return;
      }
      event.preventDefault();
      const press = event.code || event.key;
      if (event.repeat && !admittedKeys.current.has(press)) return;
      const reject = () => admittedKeys.current.delete(press);
      if (gesture.do === "cancel" && (away || (follow && targetHidden()))) {
        reject();
        if (!event.repeat) {
          if (beatProtected) editor.clearRange();
          returnToEditing();
        }
        return;
      }
      if (gesture.do === "undo" || gesture.do === "redo") {
        if (!live || !readyForInput(live, gesture)) {
          reject();
          return;
        }
        admittedKeys.current.add(press);
        if (follow?.enabled) editor.setFollowing(false);
        if (barWait) setBarWait(false);
        void editor.perform(gesture);
        return;
      }
      if (beatProtected && (SHEET_WRITES.has(gesture.do) || gesture.do === "bars")) {
        reject();
        if (!event.repeat && editor.beatCommandsBlocked()) void editor.perform(gesture);
        return;
      }
      const deletes = gesture.do === "delete" || gesture.do === "eraseDigit";
      const bars =
        gesture.do === "bars" ||
        gesture.do === "extendBars" ||
        gesture.do === "extendBarsTo" ||
        gesture.do === "selectAllBars" ||
        (deletes && Boolean(marked.range || state.range || live?.range));
      if (
        event.repeat &&
        (bars ||
          deletes ||
          gesture.do === "extendBeats" ||
          gesture.do === "cancel" ||
          gesture.do === "confirm" ||
          gesture.do === "addTone")
      ) {
        reject();
        return;
      }
      if (gesture.do === "extendBeats" && (!live || !readyForInput(live, gesture))) {
        reject();
        return;
      }
      if (bars && !readyForBars(live)) {
        reject();
        return;
      }
      // These moves use the queued caret, including while its next window is being loaded or drawn.
      const navigation =
        live?.page.score.session === score.session &&
        (gesture.do === "bar" || gesture.do === "time" || gesture.do === "edge" || gesture.do === "goto");
      const hidden = !bars && gesture.do !== "extendBeats" && targetHidden();
      if (!live || (!bars && (!navigation || hidden) && !readyForInput(live, gesture))) {
        reject();
        return;
      }
      admittedKeys.current.add(press);
      if (hidden) returnToEditing();
      else if (follow?.enabled) {
        keepBrowsing();
        editor.setFollowing(false);
      }
      if (barWait) setBarWait(false);
      if (gesture.do === "extendBeats") void editor.perform(gesture, live.page.score);
      else void performInScore(gesture, live);
    } else if (space) {
      event.preventDefault();
      if (drag && !drag.moved) retireBeatDrag();
      const { phase } = editor.playback();
      if (
        !event.repeat &&
        (phase === "playing" ||
          phase === "starting" ||
          (!drag?.moved && (!beatProtected || editor.beatCommandsBlocked())))
      ) {
        editor.togglePlayback();
      }
    }
  };

  function pointerOnDrawing(event: MouseEvent) {
    const inner = host.current;
    const live = editor.state();
    // The width can change before ResizeObserver has reported it to React.
    if (
      !live ||
      !drawingAccepts(live) ||
      !current ||
      !inner ||
      !(event.target instanceof Element) ||
      !inner.parentElement?.contains(event.target) ||
      event.target.closest(".message")
    )
      return null;
    const origin = inner.getBoundingClientRect();
    return { shown: current, live, x: event.clientX - origin.left, y: event.clientY - origin.top };
  }

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (onHeading(event.target) || passageDrag.current) return;
    contextTicket.current += 1;
    if (event.button === 0 && event.isPrimary && heldPointer.current === null) {
      heldPointer.current = event.pointerId;
      editor.setRestoreSheetPointer(true);
      syncStructure();
    }
    if (away) {
      // A hit on playback ink has no editing target, even when it reveals the edit page.
      if (event.pointerType === "touch") return;
      event.preventDefault();
      returnToEditing(true);
      return;
    }
    if (event.button !== 0) return;
    const pointer = pointerOnDrawing(event);
    if (!pointer) return;
    const { shown, live, x, y } = pointer;
    const geometry = shown.layout.geometry;
    const hit = clickAt(shown, live, x, y);
    if (hit === FOREIGN_INK) {
      event.preventDefault();
      blockClick.current = true;
      return;
    }
    if (follow?.enabled) {
      keepBrowsing();
      editor.setFollowing(false);
    }
    // The thin end barline is a separate whole-measure target.
    const barline =
      !hit?.note &&
      hit?.ink !== "rest" &&
      geometry.lines.find(
        ({ right, top, gap, count }) =>
          Math.abs(x - right) <= Math.min(4, gap / 2) && y >= top - gap / 2 && y <= top + (count - 0.5) * gap,
      );
    if (event.shiftKey && live.range?.kind !== "bars") return;
    if (event.shiftKey || barline) {
      const measure = (barline || hit || linesAt(geometry, x, y))?.measure;
      const point = shown.score.measures.find((bar) => bar.measure === measure);
      if (point) {
        event.preventDefault();
        event.currentTarget.focus({ preventScroll: true });
        const anchor = event.shiftKey && live.range?.kind === "bars" ? live.range.anchor : point;
        void editor.selectBars(anchor, point, live.page.score);
      }
      return;
    }
    if (!hit) return;
    if (
      event.isPrimary &&
      event.pointerType !== "touch" &&
      !event.altKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      !live.typed &&
      !chooserOpen(editor, live) &&
      beatHit(live, hit)
    ) {
      event.preventDefault();
      event.currentTarget.focus({ preventScroll: true });
      passageDrag.current = { pointer: event.pointerId, shown, basis: live, anchor: hit, x, y, moved: false };
      return;
    }
    void editor.perform({ do: "click", click: hit });
  };

  function moveBeatDrag(event: PointerEvent<HTMLDivElement>) {
    const drag = passageDrag.current;
    if (!drag || drag.pointer !== event.pointerId || drag.moved) return;
    const origin = host.current?.getBoundingClientRect();
    if (origin && Math.hypot(event.clientX - origin.left - drag.x, event.clientY - origin.top - drag.y) >= 5) {
      drag.moved = true;
      blockClick.current = true;
    }
  }

  function endBeatDrag(event: PointerEvent<HTMLDivElement>) {
    const drag = passageDrag.current;
    if (!drag || drag.pointer !== event.pointerId) return;
    const { ownerDocument } = event.currentTarget;
    const pointer = pointerOnDrawing(event);
    if (
      event.type !== "pointerup" ||
      event.button !== 0 ||
      ownerDocument.visibilityState !== "visible" ||
      ownerDocument.activeElement !== event.currentTarget ||
      !pointer ||
      pointer.shown !== drag.shown ||
      pointer.live !== drag.basis ||
      chooserOpen(editor, pointer.live)
    ) {
      retireBeatDrag();
      return;
    }
    moveBeatDrag(event);
    passageDrag.current = null;
    const { shown, live, x, y } = pointer;
    const hit = clickAt(shown, live, x, y);
    if (hit === FOREIGN_INK) {
      blockClick.current = true;
      return;
    }
    if (!drag.moved) {
      void editor.perform({ do: "click", click: drag.anchor });
      return;
    }
    if (hit && beatHit(live, hit)) editor.selectBeats(drag.anchor, hit);
  }

  function openMeasureContext(
    point: BarPoint,
    source: ScoreWindow,
    from: HTMLElement,
    x: number,
    y: number,
    ink?: { x: number; y: number },
  ) {
    const ticket = ++contextTicket.current;
    const before = editor.state();
    const matchesDrawing = (target: EditorState | null): target is EditorState =>
      target !== null &&
      target.page.score === source &&
      target.page.staff === before?.page.staff &&
      contextTicket.current === ticket &&
      target.range?.kind !== "beats" &&
      marked.range?.kind !== "beats" &&
      !editor.beatCommandsBlocked() &&
      drawingAccepts(target);

    const visiblePoint = () => {
      if (!ink || !sheet.current || !host.current) return false;
      const client = sheetClient(sheet.current);
      const origin = host.current.getBoundingClientRect();
      const left = origin.left + ink.x;
      const top = origin.top + ink.y;
      return left >= client.x && left < client.x + client.width && top >= client.y && top < client.y + client.height;
    };

    if (
      !matchesDrawing(before) ||
      chooserOpen(editor, before) ||
      !(ink ? visiblePoint() : readyForBars(before)) ||
      !current?.score.measures.some(({ number, measure }) => number === point.number && measure === point.measure)
    ) {
      return;
    }

    if (follow?.enabled) {
      keepBrowsing();
      editor.setFollowing(false);
    }
    const drawingGate = (target: EditorState | null) =>
      matchesDrawing(target) &&
      visiblePoint() &&
      target.range?.kind === "bars" &&
      containsBar(target.range, point.number);
    const open = (target: EditorState) =>
      onMeasureContext({ state: target, from, x, y, ...(ink ? { drawingGate } : {}) });

    if (before.range?.kind === "bars" && containsBar(before.range, point.number)) {
      open(before);
      return;
    }
    void editor.selectBars(point, point, source).then(() => {
      const live = editor.state();
      if (
        !matchesDrawing(live) ||
        chooserOpen(editor, live) ||
        (ink && !visiblePoint()) ||
        live.range?.kind !== "bars" ||
        live.range.anchor.measure !== point.measure ||
        live.range.focus.measure !== point.measure
      ) {
        return;
      }
      open(live);
    });
  }

  const onContextMenu = (event: MouseEvent<HTMLDivElement>) => {
    if (onHeading(event.target)) {
      event.preventDefault();
      return;
    }
    if (away || blockClick.current) {
      event.preventDefault();
      blockClick.current = false;
      if (away) returnToEditing(true);
      return;
    }
    if (event.target instanceof Element && host.current?.parentElement?.contains(event.target)) event.preventDefault();
    const pointer = pointerOnDrawing(event);
    if (!pointer) return;
    const { shown, live, x, y } = pointer;
    const click = clickAt(shown, live, x, y);
    if (click === FOREIGN_INK) return;
    const hit = click ?? linesAt(shown.layout.geometry, x, y);
    const point = shown.score.measures.find(({ measure }) => measure === hit?.measure);
    if (!point) return;
    openMeasureContext(point, live.page.score, event.currentTarget, event.clientX, event.clientY, { x, y });
  };

  const first = score.measures[0]?.number ?? 1;
  const last = first + score.measures.length - 1;
  const spoken = `Bar ${currentStop(state).number}, ${describe(state)}`;
  const heading = (
    <ScoreHeading
      track={trackName(part.instrument, state, index)}
      instrument={part.instrument}
      tempo={state.page.constantQuarterTempo}
      scale={scale}
      metadata={state.page.songMetadata}
      tuneElectric={tuneElectric}
    />
  );
  return (
    <div
      ref={sheet}
      className="sheet"
      role="application"
      aria-label="Score"
      aria-describedby="caret-text"
      aria-activedescendant={state.problem?.kind === "choose" ? "picked" : undefined}
      data-fixed-page={fixedPageWidth !== null || undefined}
      style={fixedPageWidth === null ? undefined : ({ "--fixed-page-width": `${fixedPageWidth}px` } as CSSProperties)}
      // biome-ignore lint/a11y/noNoninteractiveTabindex: the score is the editor
      tabIndex={0}
      onKeyDown={onKeyDown}
      onBlur={retireBeatDrag}
      onPointerDownCapture={(event) => {
        if (event.isPrimary && !passageDrag.current) blockClick.current = away;
      }}
      onPointerDown={onPointerDown}
      onPointerMove={moveBeatDrag}
      onPointerUp={endBeatDrag}
      onPointerCancel={endBeatDrag}
      onLostPointerCapture={endBeatDrag}
      onPointerLeave={endBeatDrag}
      onClickCapture={(event) => {
        if (!blockClick.current || event.detail === 0 || onHeading(event.target) || onPrintedSection(event.target))
          return;
        blockClick.current = false;
        event.preventDefault();
        event.stopPropagation();
        if (away) returnToEditing(true);
      }}
      onContextMenu={onContextMenu}
      onWheel={takeOverScroll}
      onTouchMove={takeOverScroll}
      onScroll={(event) => {
        const { scrollLeft, scrollTop } = event.currentTarget;
        const expected = moved.current;
        moved.current = null;
        if (
          follow?.enabled &&
          host.current?.clientWidth === width &&
          editable.current?.clientWidth === viewportWidth &&
          event.currentTarget.clientHeight === height &&
          (!expected || expected.left !== scrollLeft || expected.top !== scrollTop)
        ) {
          takeOverScroll();
        }
        syncEditing();
        syncWrittenTools();
        syncPassage();
        syncStructure();
      }}
      data-following={follow?.enabled || undefined}
    >
      {(away || (follow && !follow.enabled && editingBlocked) || follow?.message) && (
        <div className="follow-notice">
          <span role="status">
            {follow?.message ??
              (away ? (playbackPage?.score ? "Playback view · Read only" : "Loading playback page…") : "")}
          </span>
          {(away || editingBlocked) && (
            <button
              type="button"
              data-score-temporary=""
              onPointerDown={(event) => {
                blockClick.current = false;
                event.stopPropagation();
              }}
              onClick={() => returnToEditing(true)}
            >
              Return to editing
            </button>
          )}
        </div>
      )}
      <div ref={editable} className="editable-score" inert={away}>
        {first > 1 && <MoreBars label="Earlier bars" onUse={() => void goToBar(first - 1)} />}
        {showSeparateMessage && <Message box={message} editor={editor} state={state} guide={null} width={width} />}
        {barWait && !state.problem && (
          <p className="bar-drawing-wait" role="status">
            Wait for the score drawing before using bar commands.
          </p>
        )}
        {/* The accepted page supplies its heading while the drawing is still being prepared. */}
        {!away && score.measures[0]?.number === 1 && heading}
        <div className="page">
          <div
            ref={host}
            className="drawing"
            aria-hidden="true"
            style={showInk ? undefined : { visibility: "hidden" }}
          />
          {shown && showInk && marks && (
            <div className="marks" aria-hidden="true" data-voice={markedVoice}>
              <div ref={around} className="around" style={at(marks.around)} />
              {marked.range?.kind === "bars" && (
                <MeasureSelection score={shown.score} geometry={shown.layout.geometry} range={marked.range} />
              )}
              {current && marked.range?.kind === "beats" && (
                <BeatSelection
                  page={marked.page}
                  geometry={current.layout.geometry}
                  range={marked.range}
                  view={marked.view}
                  focusRef={beatFocus}
                />
              )}
              {current && !failure && (
                <Playhead
                  editor={editor}
                  shown={current}
                  staff={state.page.staff}
                  voice={state.page.voice}
                  isCurrent={() => {
                    const live = editor.state()?.page;
                    return (
                      !away &&
                      !editor.follow()?.page &&
                      !navigationPending() &&
                      stage?.shown === current &&
                      host.current?.clientWidth === request.width &&
                      live?.score === score &&
                      live.staff === state.page.staff &&
                      live.voice === state.page.voice
                    );
                  }}
                  onReveal={(ink) => {
                    if (host.current) reveal(ink, host.current);
                  }}
                />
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
          {!away &&
            shown &&
            showInk &&
            painted?.sections.map((section) => (
              <PrintedSectionButton
                key={`${shown.generation}:${section.index}`}
                section={section}
                state={state}
                disabled={sectionsDisabled}
                isCurrent={(target, button) => sectionGate.current?.(shown, section, target, button) === true}
                onEdit={onEditSection}
              />
            ))}
          {music && (
            <Message box={message} editor={editor} state={state} guide={music.guide} width={music.messageWidth} />
          )}
        </div>
        {last < score.measureCount && <MoreBars label="Later bars" onUse={() => void goToBar(last + 1)} />}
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
      </div>
      <FollowDrawing
        editor={editor}
        page={playbackPage}
        heading={heading}
        width={width}
        scale={scale}
        staff={state.page.staff}
        voice={state.page.voice}
        createRenderer={createRenderer}
        isActive={isPlaybackPage}
        onReveal={reveal}
      />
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
      data-score-temporary=""
      onPointerDown={(event) => event.stopPropagation()}
      onClick={(event) => {
        onUse();
        event.currentTarget.closest<HTMLElement>(".sheet")?.focus({ preventScroll: true });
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
  let style: CSSProperties = { position: "sticky", top: 0 };
  if (guide) {
    const maxWidth = 300;
    const left = Math.max(0, Math.min(guide.x - 20, width - maxWidth));
    style = { left, minWidth: Math.min(maxWidth, guide.x - left + 1), top: guide.y + guide.height + 14 };
  }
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
