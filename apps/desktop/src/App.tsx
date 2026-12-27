import { createAlphaTabRenderer, type Renderer } from "@too-loud/notation-adapter";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { selectedBeats } from "./editor/beat-selection.ts";
import {
  currentBar,
  currentStop,
  type Editor,
  type EditorState,
  electricTuningTarget,
  type Gesture,
  isFretted,
  isTechnique,
  type SectionDraft,
  type SongInformationDraft,
  type TuningDraft,
} from "./editor/editor.ts";
import { isMac } from "./editor/keys.ts";
import type { PrintedSectionTarget } from "./editor/PrintedSections.tsx";
import { Score, type ScoreInputGate } from "./editor/Score.tsx";
import { describe } from "./editor/words.ts";
import { ImportScore } from "./ImportScore.tsx";
import { ProjectDialog, Projects, SongFeedback, Transport } from "./SongControls.tsx";
import type { ScoreChoice } from "./session/protocol.ts";
import { type BarDrawingGate, BarMenus, chooserOpen, type MeasureContext } from "./workspace/BarMenus.tsx";
import {
  command,
  INSPECTOR_KEYS,
  type InspectorPage,
  option,
  PaneToggles,
  paneShortcut,
  Tool,
  usePanes,
} from "./workspace/Frame.tsx";
import { Icon } from "./workspace/Icons.tsx";
import { boundsOf } from "./workspace/MeasureSelection.tsx";
import { activeTrackName } from "./workspace/overview.ts";
import { Palette } from "./workspace/Palette.tsx";
import { GlobalView, Inspector } from "./workspace/Panels.tsx";
import { SectionDialog } from "./workspace/SectionDialog.tsx";
import { SongInformation, SongInformationDialog } from "./workspace/SongInformation.tsx";
import { type ActivateTrack, TrackButtons } from "./workspace/TrackButtons.tsx";
import { ScoreTuningButton, TrackTuning, TuningDialog } from "./workspace/TuningDialog.tsx";
import { ZoomMenu } from "./workspace/ZoomMenu.tsx";
import "./workspace/frame.css";

const SCORES = [
  { choice: "guitar", title: "Guitar, 8 empty bars", tab: "Guitar" },
  { choice: "electricGuitar6", title: "Electric guitar, 6 strings", tab: "Electric 6" },
  { choice: "electricGuitar7", title: "Electric guitar, 7 strings", tab: "Electric 7" },
  { choice: "electricGuitar8", title: "Electric guitar, 8 strings", tab: "Electric 8" },
  { choice: "electricGuitar9", title: "Electric guitar, 9 strings", tab: "Electric 9" },
  { choice: "longGuitar", title: "Guitar riff, 256 bars", tab: "Guitar riff" },
  { choice: "guitarDuo", title: "Guitar duo, 20 bars", tab: "Guitar duo" },
  { choice: "piano", title: "Piano", tab: "Piano" },
  { choice: "percussion", title: "Drums", tab: "Drums" },
  { choice: "clarinet", title: "Clarinet in B♭", tab: "Clarinet in B♭" },
] as const satisfies readonly { readonly choice: ScoreChoice; readonly title: string; readonly tab: string }[];

/** Sizes of the score in percent. 100 is easy to read from a normal distance. */
const SIZES = [60, 80, 100, 125, 160, 200];
const NORMAL_SIZE = 2;
const NORMAL_SCALE = 1.25;
const FIXED_PAGE_WIDTH = 1280;
const larger = (size: number) => Math.min(size + 1, SIZES.length - 1);
const smaller = (size: number) => Math.max(size - 1, 0);

/** Gives the keyboard back to the music. */
const focusScore = () => document.querySelector<HTMLElement>(".sheet")?.focus({ preventScroll: true });

/** A click beside the controls takes nothing away from the score. */
function keepFocus(event: MouseEvent) {
  const { target } = event;
  if (!(target instanceof Element) || !target.closest(".bar, .document-strip, .editing-palette")) return;
  if (!target.closest("button, input, label, select")) event.preventDefault();
}

/** A move within the loaded grid can run immediately, even during a note redraw. */
function leavesWindow(state: EditorState, gesture: Gesture): boolean {
  const { score, stops } = state.page;
  const current = currentStop(state).number;
  let target: number;
  switch (gesture.do) {
    case "goto":
      target = Math.min(Math.max(gesture.bar, 1), score.measureCount);
      break;
    case "time":
      if (stops[state.caret + gesture.by]) return false;
      target = current + gesture.by;
      break;
    case "bar":
      target = current + gesture.by;
      break;
    default:
      return false;
  }
  return target >= 1 && target <= score.measureCount && !score.measures.some(({ number }) => number === target);
}

interface AppProps {
  readonly editor: Editor;
  /** Draws the score. A test may slow it down. */
  readonly createRenderer?: () => Renderer;
}

export function App({ editor, createRenderer = createAlphaTabRenderer }: AppProps) {
  const state = useSyncExternalStore(editor.subscribe, editor.state);
  const techniqueAvailable = useSyncExternalStore(editor.subscribeTechniqueAvailability, editor.techniqueAvailable);
  const beatBlocked = useSyncExternalStore(editor.subscribeBeatAvailability, editor.beatCommandsBlocked);
  const tieAvailable = useSyncExternalStore(editor.subscribeTieAvailability, editor.tieAvailable);
  const [songDraft, setSongDraft] = useState<SongInformationDraft | null>(null);
  const [sectionDraft, setSectionDraft] = useState<SectionDraft | null>(null);
  const [tuningDraft, setTuningDraft] = useState<TuningDraft | null>(null);
  const sectionOpener = useRef<PrintedSectionTarget | null>(null);
  const tuningOpener = useRef<HTMLButtonElement | null>(null);
  const [size, setSize] = useState(NORMAL_SIZE);
  const [fixedPage, setFixedPage] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [context, setContext] = useState<MeasureContext | null>(null);
  const drawingGate = useRef<BarDrawingGate | null>(null);
  const inputGate = useRef<ScoreInputGate | null>(null);
  const revealHiddenDraft = useRef<(() => boolean) | null>(null);
  const [editingBlocked, setEditingBlocked] = useState(false);
  const [barActionsBlocked, setBarActionsBlocked] = useState(false);
  const [tieReady, setTieReady] = useState<EditorState | null>(null);
  const [techniqueReady, setTechniqueReady] = useState<EditorState | null>(null);
  const [dynamicReady, setDynamicReady] = useState<{ state: EditorState; attack: boolean; bar: boolean } | null>(null);
  const onDynamicReady = useCallback((state: EditorState, attack: boolean, bar: boolean) => {
    setDynamicReady((previous) =>
      previous?.state === state && previous.attack === attack && previous.bar === bar
        ? previous
        : attack || bar
          ? { state, attack, bar }
          : null,
    );
  }, []);
  const [importPanelOpen, setImportPanelOpen] = useState(false);
  const clearContext = useCallback(() => setContext(null), []);
  const { layout, toggle } = usePanes();
  const { palette, inspector, global, overlay } = layout;
  const [inspectorPage, setInspectorPage] = useState<InspectorPage>("Track");
  const sessionReady = state !== null;
  const activation = useRef({ ticket: 0, pending: 0, focus: 0 });
  const navigationPending = useCallback(() => activation.current.pending > 0, []);
  const duringNavigation = async <T,>(run: () => Promise<T>): Promise<T> => {
    const clock = activation.current;
    clock.pending += 1;
    try {
      return await run();
    } finally {
      clock.pending -= 1;
    }
  };

  const restoreFromTextDraft = useCallback(() => {
    const current = editor.state();
    if (current && !chooserOpen(editor, current)) focusScore();
  }, [editor]);
  const songInformationDisabled = importPanelOpen || editingBlocked;
  const editSongInformation = () => {
    if (songInformationDisabled || navigationPending() || chooserOpen(editor, editor.state())) return;
    const draft = editor.beginSongInformation();
    if (draft) setSongDraft(draft);
  };

  const sectionBlocked = songInformationDisabled || barActionsBlocked;
  const editSection = (printed?: PrintedSectionTarget) => {
    const live = editor.state();
    if (
      sectionBlocked ||
      !live ||
      live !== state ||
      navigationPending() ||
      !editor.sectionAvailable() ||
      chooserOpen(editor, live) ||
      !drawingGate.current?.(live) ||
      (printed && !printed.isCurrent(live))
    )
      return;
    const draft = editor.beginSection(live, printed?.at);
    if (!draft) return;

    sectionOpener.current = printed ?? null;
    setSectionDraft(draft);
  };
  const restoreFromSection = useCallback(() => {
    const printed = sectionOpener.current;
    sectionOpener.current = null;
    if (!printed) {
      restoreFromTextDraft();
      return;
    }
    // The dialog's cleanup can run before the sheet has committed the new drawing and availability.
    queueMicrotask(() => {
      const current = editor.state();
      if (!current || chooserOpen(editor, current)) return;
      if (printed.isCurrent(current)) printed.button.focus({ preventScroll: true });
      else focusScore();
    });
  }, [editor, restoreFromTextDraft]);

  const tuningPainted = () => {
    const live = editor.state();
    return (
      !sectionBlocked &&
      !navigationPending() &&
      live !== null &&
      !chooserOpen(editor, live) &&
      drawingGate.current?.(live) === true
    );
  };
  const tuningTarget = state && electricTuningTarget(state);
  const editTuning = (button: HTMLButtonElement) => {
    if (!state || state !== editor.state() || !tuningPainted()) return;
    const draft = editor.beginTuning(state);
    if (!draft) return;
    tuningOpener.current = button;
    setTuningDraft(draft);
  };
  const restoreFromTuning = useCallback(() => {
    const opener = tuningOpener.current;
    if (opener?.isConnected) opener.focus({ preventScroll: true });
    else restoreFromTextDraft();
  }, [restoreFromTextDraft]);

  const navigate = async (gesture: Gesture, onReveal?: () => void) => {
    if (revealHiddenDraft.current?.()) {
      onReveal?.();
      return;
    }
    await duringNavigation(async () => {
      const awaitingAnswer = () => {
        const problem = editor.state()?.problem;
        return Boolean(problem && problem.kind !== "refused");
      };
      editor.setFollowing(false);
      await editor.perform(gesture);
      // The gesture queue can report idle while it is parked at a question.
      while (awaitingAnswer()) {
        await new Promise<void>((resolve) => {
          const stop = editor.subscribe(() => {
            if (awaitingAnswer()) return;
            stop();
            resolve();
          });
        });
        await editor.idle();
      }
    });
  };

  const performInScore = (gesture: Gesture, live: EditorState): Promise<void> => {
    if (gesture.do === "tie") {
      const drawing = inputGate.current;
      const placed = (target: EditorState) =>
        drawing !== null && inputGate.current === drawing && !chooserOpen(editor, target) && drawing(target, gesture);
      if (live !== state || tieReady !== live || importPanelOpen || !editor.tieAvailable() || !placed(live))
        return Promise.resolve();
      const done = editor.perform(gesture, live.page.score, placed);
      focusScore();
      return done;
    }
    return leavesWindow(live, gesture) ? navigate(gesture) : editor.perform(gesture, live.page.score);
  };
  const goToBar = (bar: number, onReveal?: () => void) => navigate({ do: "goto", bar }, onReveal);

  useEffect(() => {
    const changed = () => {
      activation.current.focus += 1;
    };
    document.addEventListener("focusin", changed);
    window.addEventListener("blur", changed);
    return () => {
      document.removeEventListener("focusin", changed);
      window.removeEventListener("blur", changed);
      changed();
    };
  }, []);

  const activateTrack: ActivateTrack = (staff, state, point) => {
    if (revealHiddenDraft.current?.()) return;
    editor.setFollowing(false);
    const source = state.page.score;
    const clock = activation.current;
    const origin = document.activeElement;
    const focus = clock.focus;
    const ticket = ++clock.ticket;
    void duringNavigation(() =>
      point ? editor.goToMeasure(point, source, staff) : editor.selectTrack(staff, source),
    ).then((ok) => {
      const live = editor.state();
      if (
        ok &&
        clock.ticket === ticket &&
        clock.focus === focus &&
        origin === document.activeElement &&
        live?.page.score.session === source.session &&
        live.page.staff === staff &&
        (!point || currentStop(live).measure === point.measure) &&
        !chooserOpen(editor, live)
      ) {
        focusScore();
      }
    });
  };

  const start = useCallback(() => {
    editor.open("guitar").catch((error: unknown) => setFailure(String(error)));
  }, [editor]);
  useEffect(start, [start]);
  useEffect(() => () => editor.stopPlayback(), [editor]);

  const percent = SIZES[size] ?? 100;

  // The size belongs to the window, so its keys work wherever the focus is.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        !(isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey) ||
        event.altKey
      )
        return;
      if (event.key === "+" || event.key === "=") setSize(larger);
      else if (event.key === "-") setSize(smaller);
      else if (event.key === "0") setSize(NORMAL_SIZE);
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  useEffect(() => {
    window.addEventListener("mousedown", keepFocus);
    return () => window.removeEventListener("mousedown", keepFocus);
  }, []);

  useLayoutEffect(() => {
    if (!sessionReady) return;
    function paneInputBlocked({ target }: KeyboardEvent) {
      return (
        chooserOpen(editor, editor.state()) ||
        Boolean(document.querySelector('dialog[open], [role="menu"]')) ||
        (target instanceof HTMLElement &&
          (target.isContentEditable || target.matches("input:read-write, textarea:read-write, select")))
      );
    }

    function protectBrowserDefault(event: KeyboardEvent) {
      if (!paneShortcut(event)) return;
      // A focused control or dialog may stop propagation before the workspace can handle F5.
      if (event.repeat || (event.key === INSPECTOR_KEYS.Song && paneInputBlocked(event))) event.preventDefault();
    }

    function switchPane(event: KeyboardEvent) {
      const shortcut = paneShortcut(event);
      if (!shortcut || event.repeat || paneInputBlocked(event)) return;
      event.preventDefault();
      if (shortcut.pane !== "inspector") {
        toggle(shortcut.pane, shortcut.pane === "palette" ? palette : global);
        return;
      }
      if (inspector && inspectorPage !== shortcut.page) {
        // Both tabs are visible and can receive focus before the current page is removed.
        document.activeElement
          ?.closest(".inspector")
          ?.querySelector<HTMLButtonElement>(`[aria-keyshortcuts="${event.key}"]`)
          ?.focus({ preventScroll: true });
      } else {
        toggle("inspector", inspector);
      }
      setInspectorPage(shortcut.page);
    }

    window.addEventListener("keydown", protectBrowserDefault, true);
    window.addEventListener("keydown", switchPane);
    return () => {
      window.removeEventListener("keydown", protectBrowserDefault, true);
      window.removeEventListener("keydown", switchPane);
    };
  }, [editor, global, inspector, inspectorPage, palette, sessionReady, toggle]);

  const trackCount = state?.page.score.parts.length ?? 0;
  const allTracks = trackCount > 1;
  const history = (gesture: "undo" | "redo") => {
    const live = editor.state();
    if (!live || !inputGate.current?.(live, { do: gesture })) return;
    editor.setFollowing(false);
    void editor.perform({ do: gesture });
  };
  const onPaletteInput = (gesture: Gesture) => {
    const live = editor.state();
    if (gesture.do === "tie") {
      if (live) void performInScore(gesture, live);
      return;
    }
    if (gesture.do === "dynamic") {
      const placed = (target: EditorState) => !chooserOpen(editor, target) && !!inputGate.current?.(target, gesture);
      if (
        !live ||
        live !== state ||
        importPanelOpen ||
        dynamicReady?.state !== live ||
        !(gesture.note === null ? dynamicReady.bar : dynamicReady.attack) ||
        !editor.dynamicAvailable() ||
        !placed(live)
      ) {
        return;
      }
      void editor.perform(gesture, live.page.score, placed);
      focusScore();
      return;
    }
    if (isTechnique(gesture)) {
      const placed = (target: EditorState) => !chooserOpen(editor, target) && !!inputGate.current?.(target, gesture);
      if (!live || techniqueReady !== live || !editor.canSetTechnique(gesture) || !placed(live)) return;
      void editor.perform(gesture, live.page.score, placed);
      focusScore();
      return;
    }
    if (live && state?.page.staff === live.page.staff && inputGate.current?.(live, gesture, gesture.do === "delete")) {
      editor.setFollowing(false);
      void performInScore(gesture, live);
    }
  };
  return (
    <div
      className="window"
      data-palette={Boolean(state && palette && overlay !== "palette")}
      data-inspector={Boolean(state && inspector && overlay !== "inspector")}
      data-overview={Boolean(state && global)}
      data-overlay={state ? overlay : undefined}
      data-multi-track={allTracks || undefined}
      data-many-tracks={trackCount > 2 || undefined}
    >
      <header className="bar">
        <div className="window-tools">
          <h1 className="brand">
            <Icon name="mark" />
            <span className="spoken">Too Loud</span>
          </h1>
          <BarMenus
            editor={editor}
            state={state}
            context={context}
            clearContext={clearContext}
            drawingGate={drawingGate}
            editingBlocked={barActionsBlocked}
          />
          <PaneToggles layout={layout} toggle={toggle} />
          <fieldset className="tools size" aria-label="Size">
            <Tool label="Smaller" hint={`${command}−`} disabled={size === 0} onUse={() => setSize(smaller)}>
              <Icon name="minus" />
            </Tool>
            <ZoomMenu
              key={state?.page.score.session}
              sizes={SIZES}
              size={size}
              onSelect={setSize}
              disabled={Boolean(
                songDraft || sectionDraft || tuningDraft || importPanelOpen || chooserOpen(editor, state),
              )}
            />
            <Tool
              label="Larger"
              hint={`${command}+`}
              disabled={size === SIZES.length - 1}
              onUse={() => setSize(larger)}
            >
              <Icon name="plus" />
            </Tool>
            <Tool label="Fixed page width" pressed={fixedPage} onUse={() => setFixedPage((fixed) => !fixed)}>
              <svg viewBox="0 0 24 24" width="17" height="17" aria-hidden="true" focusable="false">
                <path
                  d="M5 3.5h11l3 3v14H5zM16 3.5v3h3M8 13h8m-8-2v4m8-4v4"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.7"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            </Tool>
          </fieldset>
          <fieldset className="tools history" aria-label="History">
            <Tool
              label="Undo"
              hint={`${command}Z`}
              disabled={
                editingBlocked ||
                (!state?.page.canUndo && !state?.typed && (!state?.problem || state.problem.kind === "refused"))
              }
              onUse={() => history("undo")}
            >
              <Icon name="undo" />
            </Tool>
            <Tool
              label="Redo"
              hint={isMac ? "⇧⌘Z" : "Ctrl+Y"}
              disabled={editingBlocked || !state?.page.canRedo}
              onUse={() => history("redo")}
            >
              <Icon name="redo" />
            </Tool>
          </fieldset>
        </div>
        <Transport editor={editor} state={state} onNavigate={navigate} />
      </header>
      <DocumentStrip
        editor={editor}
        state={state}
        activateTrack={!inspector && !global ? activateTrack : undefined}
        onImportPanelChange={setImportPanelOpen}
        draftingText={songDraft !== null || sectionDraft !== null || tuningDraft !== null}
      />
      {state && palette && (
        <Palette
          editor={editor}
          beatBlocked={beatBlocked}
          state={state}
          techniqueReady={techniqueAvailable && techniqueReady === state && !importPanelOpen}
          tieReady={tieAvailable && tieReady === state && !importPanelOpen}
          dynamicAttackReady={dynamicReady?.state === state && dynamicReady.attack && !importPanelOpen}
          dynamicBarReady={dynamicReady?.state === state && dynamicReady.bar && !importPanelOpen}
          editingBlocked={editingBlocked}
          {...(!sectionBlocked && { onEditSection: editSection })}
          onUse={onPaletteInput}
        />
      )}
      <main>
        {state && (
          <Score
            editor={editor}
            state={state}
            scale={(NORMAL_SCALE * percent) / 100}
            fixedPageWidth={fixedPage ? (FIXED_PAGE_WIDTH * percent) / 100 : null}
            createRenderer={createRenderer}
            onMeasureContext={setContext}
            drawingGate={drawingGate}
            inputGate={inputGate}
            revealHiddenDraft={revealHiddenDraft}
            onTieReady={setTieReady}
            onTechniqueReady={setTechniqueReady}
            onDynamicReady={onDynamicReady}
            onEditingBlocked={setEditingBlocked}
            onBarActionsBlocked={setBarActionsBlocked}
            navigationPending={navigationPending}
            performInScore={performInScore}
            goToBar={goToBar}
            sectionBlocked={sectionBlocked}
            onEditSection={editSection}
            tuneElectric={
              tuningTarget && (
                <ScoreTuningButton
                  editor={editor}
                  disabled={sectionBlocked}
                  strings={tuningTarget.instrument.strings}
                  onEdit={editTuning}
                />
              )
            }
          />
        )}
        {failure && !state && (
          <p className="failure" role="alert">
            The Rust session did not answer. {failure}{" "}
            <button type="button" onClick={start}>
              Try again
            </button>
          </p>
        )}
      </main>
      {state && inspector && (
        <Inspector
          state={state}
          selection={{ page: inspectorPage, select: setInspectorPage }}
          activateTrack={activateTrack}
          tuneElectric={
            tuningTarget && (
              <TrackTuning
                editor={editor}
                disabled={sectionBlocked}
                strings={tuningTarget.instrument.strings}
                onEdit={editTuning}
                stillPainted={() => state === editor.state() && tuningPainted()}
              />
            )
          }
          songInformation={
            <SongInformation
              editor={editor}
              metadata={state.page.songMetadata}
              onEdit={editSongInformation}
              editDisabled={songInformationDisabled}
            />
          }
        />
      )}
      {state && global && (
        <GlobalView
          overview={editor.overview}
          editor={editor}
          state={state}
          focusScore={focusScore}
          activateTrack={activateTrack}
          goToBar={goToBar}
        />
      )}
      <footer className="bar">
        {state && <Position goToBar={goToBar} state={state} />}
        {state && <BarStatus state={state} />}
        {state && <Keys state={state} />}
      </footer>
      {songDraft && (
        <SongInformationDialog
          editor={editor}
          basis={songDraft}
          onClose={() => setSongDraft(null)}
          restoreFocus={restoreFromTextDraft}
        />
      )}
      {sectionDraft && (
        <SectionDialog
          editor={editor}
          basis={sectionDraft}
          onClose={() => setSectionDraft(null)}
          restoreFocus={restoreFromSection}
        />
      )}
      {tuningDraft && (
        <TuningDialog
          editor={editor}
          basis={tuningDraft}
          stillPainted={tuningPainted}
          onClose={() => setTuningDraft(null)}
          restoreFocus={restoreFromTuning}
        />
      )}
      {state?.barDecision && !editor.project().prompt && (
        <BarDecision editor={editor} decision={state.barDecision} allTracks={allTracks} />
      )}
    </div>
  );
}

export function BarStatus({ state }: { readonly state: EditorState }) {
  if (state.range?.kind === "beats") {
    const beats = selectedBeats(state.page, state.range);
    const first = beats[0]?.stop;
    const last = beats.at(-1)?.stop;
    const label =
      first && last
        ? first === last
          ? `Selected beat ${first.number}.${first.beat}`
          : `Selected beats ${first.number}.${first.beat}–${last.number}.${last.beat}`
        : "Selected beats";
    return (
      <output className="bar-status beat-status" aria-label="Beat selection scope">
        <span className="bar-action-target">{`${label} · ${activeTrackName(state)} · Voice ${state.range.voice}`}</span>
        <span className="bar-notice">{state.barNotice ?? "Read-only beat selection"}</span>
      </output>
    );
  }
  const bounds = state.range?.kind === "bars" && boundsOf(state.range);
  const target = !bounds
    ? `Current bar ${currentStop(state).number}`
    : bounds.first === bounds.last
      ? `Selected bar ${bounds.first}`
      : `Selected bars ${bounds.first}–${bounds.last}`;
  const scope = state.page.score.parts.length > 1 ? "All tracks" : "1 track";
  return (
    <output className="bar-status" aria-label="Bar action scope">
      <span className="bar-action-target">{`Bar actions · ${target} · ${scope}`}</span>
      {state.barNotice && <span className="bar-notice">{state.barNotice}</span>}
    </output>
  );
}

function BarDecision({
  editor,
  decision,
  allTracks,
}: {
  readonly editor: Editor;
  readonly decision: NonNullable<EditorState["barDecision"]>;
  readonly allTracks: boolean;
}) {
  const [shown, setShown] = useState({ decision, generation: 0 });
  if (shown.decision !== decision) setShown({ decision, generation: shown.generation + 1 });
  const paste = decision.command === "paste";
  function resolve(accept: boolean) {
    void editor.resolveBars(accept, decision);
  }
  return (
    <ProjectDialog
      key={shown.generation}
      restoreFocus
      title={
        paste
          ? `Replace bar contents${allTracks ? " on all tracks" : ""}?`
          : `Delete selected bars${allTracks ? " on all tracks" : ""}?`
      }
      cancel={() => resolve(false)}
      actions={
        <button type="button" onClick={() => resolve(true)}>
          {paste ? "Replace contents" : "Delete bars"}
        </button>
      }
    >
      {decision.message}
    </ProjectDialog>
  );
}

function DocumentStrip({
  editor,
  state,
  activateTrack,
  onImportPanelChange,
  draftingText,
}: {
  readonly editor: Editor;
  readonly state: EditorState | null;
  readonly activateTrack: ActivateTrack | undefined;
  readonly onImportPanelChange: (open: boolean) => void;
  readonly draftingText: boolean;
}) {
  const byPointer = useRef(false);
  const project = state?.page.project;
  const defaultTitle = project
    ? `Project ${project.id}`
    : state?.score === "imported"
      ? "Imported score"
      : (SCORES.find(({ choice }) => choice === state?.score)?.tab ?? "Opening score…");
  const title = state?.page.songMetadata?.title || defaultTitle;
  return (
    <section className="document-strip" aria-label="Score document">
      <div className="document-tab" aria-current="page" title={title}>
        <Icon name="document" />
        <span dir="auto">{title}</span>
      </div>
      <span className="select">
        <select
          aria-label="Open a score"
          value={state?.score ?? "guitar"}
          onPointerDown={() => (byPointer.current = true)}
          onKeyDown={() => (byPointer.current = false)}
          onChange={(event) => {
            // The list shows the new name once that score is there.
            void editor.open(event.target.value as ScoreChoice).catch(() => {});
            // Arrow keys walk through the list, so they keep the focus here.
            if (byPointer.current) focusScore();
          }}
        >
          {SCORES.map(({ choice, title: option }) => (
            <option key={choice} value={choice}>
              {option}
            </option>
          ))}
          {state?.score === "imported" && (
            <option value="imported" disabled>
              Imported score
            </option>
          )}
          {state?.score === "project" && (
            <option value="project" disabled>
              Project score
            </option>
          )}
        </select>
      </span>
      {editor.imports && (
        <ImportScore
          editor={editor}
          port={editor.imports}
          ready={state !== null}
          session={state?.page.score.session}
          revision={state?.page.score.revision}
          managed={Boolean(project)}
          focusScore={focusScore}
          onPanelChange={onImportPanelChange}
        />
      )}
      <Projects
        editor={editor}
        project={project}
        ready={state !== null}
        focusScore={focusScore}
        draftingText={draftingText}
      />
      {state && activateTrack && <TrackButtons state={state} activateTrack={activateTrack} />}
      <SongFeedback editor={editor} />
    </section>
  );
}

/** Shows where the caret is. Another bar number moves it there. */
function Position({
  goToBar,
  state,
}: {
  goToBar: (bar: number, onReveal?: () => void) => Promise<void>;
  state: EditorState;
}) {
  const { number } = currentStop(state);
  return (
    <form
      className="position"
      onSubmit={(event) => {
        event.preventDefault();
        const form = event.currentTarget;
        const bar = Number(new FormData(form).get("bar")?.toString().trim() || Number.NaN);
        if (Number.isInteger(bar)) void goToBar(bar, () => form.reset());
        focusScore();
      }}
    >
      {state.page.score.parts.length > 1 && <span className="current-track">{activeTrackName(state)} ·</span>}
      <div className="position-bar">
        <label>
          Bar{" "}
          <input
            key={`${state.page.score.session}:${number}`}
            name="bar"
            defaultValue={number}
            inputMode="numeric"
            size={3}
            autoComplete="off"
          />
        </label>{" "}
        of {state.page.score.measureCount},
      </div>
      <span className="position-detail">{describe(state)}</span>
    </form>
  );
}

/** The keys that matter where the caret is. */
function Keys({ state }: { state: EditorState }) {
  const keys: (readonly [key: string, use: string])[] = [];
  if (state.view === "tab") {
    keys.push(["0–9", "fret"], ["Enter", "end a one-digit fret"], ["← → ↑ ↓", "beat, string"]);
    keys.push([`${option}↑ ↓`, "same pitch, other string"], [`${command}↑`, "to the staff"]);
  } else if (currentBar(state).ladder.length > 0) {
    keys.push(["A–G", "write a pitch"], ["↑ ↓ Enter", "choose a pitch, write it"], ["Shift+Enter", "add to the chord"]);
    if (isFretted(state)) keys.push([`${command}↓`, "to the TAB"]);
    keys.push(["Shift+↑ ↓", "sharper, flatter"]);
  }
  keys.push(["R", "rest"], ["+ −", "longer, shorter"], ["Delete", "remove"]);
  return (
    <ul className="keys" aria-label="Keys">
      {keys.map(([key, use]) => (
        <li key={key}>
          <kbd>{key}</kbd> {use}
        </li>
      ))}
    </ul>
  );
}
