import { createAlphaTabRenderer, isStandardBass, type Renderer } from "@too-loud/notation-adapter";
import {
  type MutableRefObject,
  type RefObject,
  type SetStateAction,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { selectedBeats } from "./editor/beat-selection.ts";
import {
  type BarContextDraft,
  type BarContextKind,
  capoTarget,
  currentBar,
  currentStop,
  type Editor,
  type EditorState,
  electricTuningTarget,
  type Gesture,
  guitarStructureSupported,
  isFretted,
  isLocalFrettedTechnique,
  isPassageTechnique,
  isTechnique,
  type RepeatDraft,
  type RepeatTool,
  type SectionDraft,
  type SongInformationDraft,
  type StructureDraft,
  TECHNIQUES,
  type TechniqueKind,
  type TextEditResult,
  type TuningDraft,
  voiceNumbers,
} from "./editor/editor.ts";
import { isMac } from "./editor/keys.ts";
import type { PrintedSectionTarget } from "./editor/PrintedSections.tsx";
import { samePassagePlacement } from "./editor/passage-target.ts";
import {
  type BarContextPlacement,
  type BendPlacement,
  Score,
  type ScoreInputGate,
  type StructurePlacement,
} from "./editor/Score.tsx";
import type { ScoreExportBasis } from "./editor/score-export.ts";
import { describe } from "./editor/words.ts";
import { ImportScore } from "./ImportScore.tsx";
import { ProjectDialog, Projects, SongFeedback, Transport } from "./SongControls.tsx";
import type { PassageTechnique, ScoreChoice, StructureAction } from "./session/protocol.ts";
import { BarContextDialog } from "./workspace/BarContextDialog.tsx";
import {
  type BarDrawingGate,
  BarMenus,
  chooserOpen,
  type MeasureContext,
  scoreDialogOpen,
  withPassageRecoveryFocus,
} from "./workspace/BarMenus.tsx";
import { BendDialog } from "./workspace/BendDialog.tsx";
import { type DeskState, type DocumentDesk, NORMAL_SIZE } from "./workspace/DocumentDesk.ts";
import { DocumentTabs } from "./workspace/DocumentTabs.tsx";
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
import { activeTrack, activeTrackName } from "./workspace/overview.ts";
import { Palette } from "./workspace/Palette.tsx";
import { GlobalView, Inspector } from "./workspace/Panels.tsx";
import { type PassageDrawing, passagePlacement } from "./workspace/passage-controls.ts";
import { RepeatDialog } from "./workspace/RepeatDialog.tsx";
import { ScoreExportDialog } from "./workspace/ScoreExport.tsx";
import { SectionDialog } from "./workspace/SectionDialog.tsx";
import { SongInformation, SongInformationDialog } from "./workspace/SongInformation.tsx";
import { SCORES } from "./workspace/score-examples.ts";
import { TrackActionOpener, TrackActionsDialog } from "./workspace/TrackActions.tsx";
import { type ActivateTrack, ignoreRepeatedActivation, TrackButtons } from "./workspace/TrackButtons.tsx";
import { ScoreTuningButton, TrackTuning, TuningDialog } from "./workspace/TuningDialog.tsx";
import { ZoomMenu } from "./workspace/ZoomMenu.tsx";
import "./workspace/frame.css";
import "./workspace/document-desk.css";

/** Sizes of the score in percent. 100 is easy to read from a normal distance. */
const SIZES = [60, 80, 100, 125, 160, 200];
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

interface Documents {
  readonly desk: DocumentDesk;
  readonly view: DeskState;
  readonly restoreFocusAfter: (run: () => Promise<void>) => void;
}

interface AppProps {
  readonly editor: Editor;
  readonly documents?: Documents;
  /** Draws the score. A test may slow it down. */
  readonly createRenderer?: () => Renderer;
}

function structureControlVisible(button: HTMLButtonElement): boolean {
  if (!button.isConnected || button.closest("[inert]") || !button.getClientRects().length) return false;
  const panel = button.closest(".editing-palette, .inspector-page")?.getBoundingClientRect();
  const bounds = button.getBoundingClientRect();
  return (
    bounds.bottom > Math.max(0, panel?.top ?? 0) &&
    bounds.top < Math.min(window.innerHeight, panel?.bottom ?? window.innerHeight) &&
    bounds.right > Math.max(0, panel?.left ?? 0) &&
    bounds.left < Math.min(window.innerWidth, panel?.right ?? window.innerWidth)
  );
}

interface TrackMenu {
  readonly editor: Editor;
  readonly source: EditorState;
  readonly button: HTMLButtonElement;
  readonly entry: "inspector" | "add" | "row";
  readonly stillActive: () => boolean;
  readonly stillBound: () => boolean;
  readonly stillPlaced: StructurePlacement;
}

function trackControlVisible(control: HTMLElement, revealClippedRow = false): boolean {
  if (
    !control.isConnected ||
    control.closest("[inert]") ||
    !control.getClientRects().length ||
    getComputedStyle(control).visibility !== "visible" ||
    document.visibilityState !== "visible"
  )
    return false;
  const bounds = control.getBoundingClientRect();
  let left = 0;
  let top = 0;
  let right = window.innerWidth;
  let bottom = window.innerHeight;
  const map = control.closest<HTMLElement>(".overview-map");
  const header = map?.querySelector("thead .overview-track");
  if (header) top = Math.max(top, header.getBoundingClientRect().bottom);
  for (const selector of [".overview-map", ".global-view", ".inspector-page", ".inspector"]) {
    const pane = control.closest(selector);
    if (!pane) continue;
    const viewport = pane.getBoundingClientRect();
    left = Math.max(left, viewport.left + pane.clientLeft);
    top = Math.max(top, viewport.top + pane.clientTop);
    right = Math.min(right, viewport.left + pane.clientLeft + pane.clientWidth);
    bottom = Math.min(bottom, viewport.top + pane.clientTop + pane.clientHeight);
  }
  if (bounds.left < left || bounds.right > right) return false;
  if (bounds.top < top || bounds.bottom > bottom) {
    if (!revealClippedRow || !map) return false;
    const visibleTop = Math.max(bounds.top, top);
    const visibleBottom = Math.min(bounds.bottom, bottom);
    const x = bounds.left + bounds.width / 2;
    if (
      visibleBottom <= visibleTop ||
      !control.contains(document.elementFromPoint(x, (visibleTop + visibleBottom) / 2))
    )
      return false;
    // Bring the clicked part of the row into its map, preserving the stricter placement check for edits.
    map.scrollTop += bounds.top < top ? Math.floor(bounds.top - top) : Math.ceil(bounds.bottom - bottom);
    return trackControlVisible(control);
  }
  // The modal makes the background inert to hit testing while we check an unsubmitted edit.
  return (
    Boolean(document.querySelector(".track-actions-dialog[open]")) ||
    control.contains(document.elementFromPoint(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2))
  );
}

interface StructureFeedback {
  readonly basis: StructureDraft;
  readonly editor: Editor;
  readonly phase: "pending" | "uncertain" | "failed";
  readonly message: string;
  readonly checking?: boolean;
}

export function App({ editor, documents, createRenderer = createAlphaTabRenderer }: AppProps) {
  const desk = documents?.desk;
  const active = documents?.view.active;
  const closeBlocked = Boolean(documents?.view.prompt || documents?.view.closing || documents?.view.checkingClose);
  const [legacySize, setLegacySize] = useState(NORMAL_SIZE);
  const [legacyFixedPage, setLegacyFixedPage] = useState(false);
  const size = active?.view.size ?? legacySize;
  const fixedPage = active?.view.fixedPage ?? legacyFixedPage;
  const setSize = useCallback(
    (update: SetStateAction<number>) => {
      if (desk && active) {
        const next = typeof update === "function" ? update(active.view.size) : update;
        desk.updateView(active.id, { size: next });
      } else {
        setLegacySize(update);
      }
    },
    [desk, active],
  );
  const toggleFixedPage = () => {
    if (desk && active) desk.updateView(active.id, { fixedPage: !active.view.fixedPage });
    else setLegacyFixedPage((fixed) => !fixed);
  };
  const state = useSyncExternalStore(editor.subscribe, editor.state);
  const projectReady = useSyncExternalStore(editor.subscribe, () => editor.project().status === "ready");
  const scoreExport = useSyncExternalStore(editor.subscribeScoreExport, editor.scoreExport);
  const scoreExportBlock = useSyncExternalStore(editor.subscribeScoreExport, editor.scoreExportBlock);
  const [exportRefusal, setExportRefusal] = useState<ScoreExportBasis | null>(null);
  const techniqueAvailable = useSyncExternalStore(editor.subscribeTechniqueAvailability, editor.techniqueAvailable);
  const beatBlocked = useSyncExternalStore(editor.subscribeBeatAvailability, editor.beatCommandsBlocked);
  const passageTechniquesReady = useSyncExternalStore(
    editor.subscribeBeatAvailability,
    () =>
      editor.state()?.range?.kind === "beats" &&
      (Object.keys(TECHNIQUES) as TechniqueKind[]).some((kind) => isPassageTechnique(kind) && editor.canPassage(kind)),
  );
  const tieAvailable = useSyncExternalStore(editor.subscribeTieAvailability, editor.tieAvailable);
  const transitionAvailable = useSyncExternalStore(editor.subscribeTransitionAvailability, editor.transitionAvailable);
  const bendAvailable = useSyncExternalStore(editor.subscribeTextEditAvailability, editor.bendAvailable);
  const barContextAvailable = useSyncExternalStore(editor.subscribeTextEditAvailability, editor.barContextAvailable);
  const repeatAvailable = useSyncExternalStore(editor.subscribeTextEditAvailability, editor.repeatAvailable);
  const capoAvailable = useSyncExternalStore(editor.subscribeTextEditAvailability, editor.capoAvailable);
  const voiceAvailable = useSyncExternalStore(editor.subscribeTextEditAvailability, editor.voiceAvailable);
  const structureAvailable = useSyncExternalStore(editor.subscribeTextEditAvailability, editor.structureAvailable);
  const [structure, setStructure] = useState<{ drawn: EditorState; windowVisible: boolean } | null>(null);
  const onStructureReady = useCallback((drawn: EditorState | null, windowVisible: boolean) => {
    setStructure((current) => {
      if (!drawn) return null;
      if (current?.drawn === drawn && current.windowVisible === windowVisible) return current;
      return { drawn, windowVisible };
    });
  }, []);
  const structurePlacement = useRef<StructurePlacement | null>(null);
  const [trackMenu, setTrackMenu] = useState<TrackMenu | null>(null);
  const [trackActionNotice, setTrackActionNotice] = useState<EditorState | null>(null);
  const pendingTrackFocus = useRef<{
    readonly menu: TrackMenu;
    readonly dialog: HTMLDialogElement;
    readonly focus: number;
  } | null>(null);
  const mapPointer = useRef<object | null>(null);
  const [mapPointerHeld, setMapPointerHeld] = useState(false);
  const onMapPointerChanged = useCallback((owner: object, held: boolean) => {
    if (held) {
      mapPointer.current = owner;
      setMapPointerHeld(true);
    } else if (mapPointer.current === owner) {
      mapPointer.current = null;
      setMapPointerHeld(false);
    }
  }, []);
  const [structureFeedback, setStructureFeedback] = useState<StructureFeedback | null>(null);
  const checkingStructure = useRef(false);
  const [songDraft, setSongDraft] = useState<SongInformationDraft | null>(null);
  const exportOpener = useRef<{
    readonly button: HTMLButtonElement;
    readonly session: string;
    readonly stillActive: () => boolean;
  } | null>(null);
  const [sectionDraft, setSectionDraft] = useState<SectionDraft | null>(null);
  const [tuningDraft, setTuningDraft] = useState<TuningDraft | null>(null);
  const [barContextDraft, setBarContextDraft] = useState<{
    basis: BarContextDraft;
    editor: Editor;
    track: string;
    stillActive: () => boolean;
    focus: Element | null;
  } | null>(null);
  const [repeatDraft, setRepeatDraft] = useState<{
    basis: RepeatDraft;
    editor: Editor;
    stillActive: () => boolean;
    focus: Element | null;
  } | null>(null);
  const barContextPlacement = useRef<BarContextPlacement | null>(null);
  const [barContextReady, setBarContextReady] = useState<EditorState | null>(null);
  const [bendDraft, setBendDraft] = useState<{
    basis: NonNullable<ReturnType<Editor["beginBend"]>>;
    editor: Editor;
    stillActive: () => boolean;
    focus: Element | null;
  } | null>(null);
  const [bendReady, setBendReady] = useState<EditorState | null>(null);
  const bendPlacement = useRef<BendPlacement | null>(null);
  const sectionOpener = useRef<PrintedSectionTarget | null>(null);
  const tuningOpener = useRef<{
    button: HTMLButtonElement;
    basis: TuningDraft;
    source: EditorState;
    editor: Editor;
    stillActive: () => boolean;
  } | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [context, setContext] = useState<MeasureContext | null>(null);
  const drawingGate = useRef<BarDrawingGate | null>(null);
  const passageDrawing = useRef<PassageDrawing | null>(null);
  const inputGate = useRef<ScoreInputGate | null>(null);
  const techniqueFocus = useRef<{ restore: () => void; retire: () => void } | null>(null);
  const revealHiddenDraft = useRef<(() => boolean) | null>(null);
  const [editingBlocked, setEditingBlocked] = useState(false);
  const [barActionsBlocked, setBarActionsBlocked] = useState(false);
  const [tieReady, setTieReady] = useState<EditorState | null>(null);
  const [transitionReady, setTransitionReady] = useState<EditorState | null>(null);
  const [techniqueReady, setTechniqueReady] = useState<EditorState | null>(null);
  const [localTechniqueReady, setLocalTechniqueReady] = useState<EditorState | null>(null);
  const [passageReady, setPassageReady] = useState<EditorState | null>(null);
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
  const cancelImport = useRef<(() => boolean) | null>(null);
  const clearContext = useCallback(() => setContext(null), []);
  const { layout, toggle } = usePanes();
  const { palette, inspector, global, overlay } = layout;
  const [inspectorPage, setInspectorPage] = useState<InspectorPage>("Track");
  const sessionReady = state !== null;
  const activation = useRef({ ticket: 0, pending: 0, focus: 0 });
  const [navigationVersion, setNavigationVersion] = useState(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: retire navigation when the active editor changes
  useLayoutEffect(() => {
    const pending = activation.current.pending > 0;
    const clock = { ticket: 0, pending: 0, focus: 0 };
    activation.current = clock;
    if (pending) setNavigationVersion((version) => version + 1);
    setContext(null);
    setTrackMenu(null);
    return () => {
      clock.ticket += 1;
    };
  }, [editor]);

  useLayoutEffect(
    () =>
      desk?.bindWindow((nativeClose) => {
        if (nativeClose && cancelImport.current?.() === false)
          return "Check the pending import result before closing the window.";
        if (document.querySelector(".import-review") && !nativeClose)
          return "Finish or cancel the import review first.";
        const exportBasis = editor.scoreExport()?.basis;
        if (exportBasis) return () => setExportRefusal(exportBasis);
        if (document.querySelector("dialog[open]")) return "Finish or cancel the open dialog first.";
        return null;
      }),
    [desk, editor],
  );

  const navigationPending = useCallback(() => activation.current.pending > 0, []);
  const duringNavigation = async <T,>(run: () => Promise<T>): Promise<T> => {
    const clock = activation.current;
    clock.pending += 1;
    if (clock.pending === 1) setNavigationVersion((version) => version + 1);
    try {
      return await run();
    } finally {
      clock.pending -= 1;
      if (clock === activation.current && clock.pending === 0) {
        // A move within the installed drawing may otherwise settle without a layout or scroll event.
        setNavigationVersion((version) => version + 1);
      }
    }
  };

  const structureBusy = structureFeedback?.phase === "pending" || structureFeedback?.phase === "uncertain";
  const openingScore = Boolean(documents?.view.opening || documents?.view.checkingOpen);
  const structureBlocked = closeBlocked || openingScore || importPanelOpen || structureBusy || context !== null;
  const commandPlaced = Boolean(state && state === structure?.drawn && !structureBlocked && !trackMenu);
  const commandReady = commandPlaced && structure?.windowVisible === true;
  const showTrackActions = state !== null && guitarStructureSupported(state);
  const trackActionsDisabled = !commandReady || !structureAvailable || mapPointerHeld;

  const activeInteraction = () => {
    const clock = activation.current;
    const ticket = clock.ticket;
    const documentActivation = desk?.state().activation;
    return () =>
      clock === activation.current && clock.ticket === ticket && desk?.state().activation === documentActivation;
  };

  const focusAfterEdit = () => {
    const stillActive = activeInteraction();
    const clock = activation.current;
    const focus = clock.focus;
    const origin = document.activeElement;
    return (session: string) => {
      const current = editor.state();
      if (
        stillActive() &&
        clock.focus === focus &&
        document.hasFocus() &&
        (document.activeElement === origin || document.activeElement === document.body) &&
        current?.page.score.session === session &&
        !scoreDialogOpen(editor, current)
      ) {
        focusScore();
      }
    };
  };

  const keepRefusedTechniqueFocus = (
    button: HTMLButtonElement,
    source: EditorState,
    gesture: Extract<Gesture, { do: "setArticulation" }>,
    done: Promise<void>,
  ) => {
    const sheet = passageDrawing.current?.sheet;
    const drawn = sheet?.querySelector(".editable-score .drawing > div");
    const doc = button.ownerDocument;
    if (!sheet || !drawn || doc.activeElement !== sheet) return;
    const stillActive = activeInteraction();
    const clock = activation.current;
    const focus = clock.focus;
    let firstCheckFinished = false;
    let refused: EditorState | null = null;
    const retire = () => {
      doc.removeEventListener("pointerdown", retire, true);
      if (techniqueFocus.current?.retire === retire) techniqueFocus.current = null;
    };
    const restore = () => {
      const current = editor.state();
      if (
        techniqueFocus.current?.retire !== retire ||
        !stillActive() ||
        clock.focus !== focus ||
        doc.activeElement !== sheet ||
        !doc.hasFocus() ||
        !sheet.contains(drawn) ||
        !structureControlVisible(button) ||
        !current ||
        !samePassagePlacement(current, source) ||
        current.typed !== source.typed ||
        editor.project().status !== "ready" ||
        scoreDialogOpen(editor, current)
      ) {
        retire();
        return;
      }
      if (!firstCheckFinished || editor.checkingTechniqueFrom(source)) return;
      if (
        current.problem?.kind !== "refused" ||
        current.problem === source.problem ||
        (refused && current !== refused) ||
        editor.documentSwitchBlock() !== null ||
        !inputGate.current?.(current, gesture)
      ) {
        retire();
        return;
      }
      refused = current;
      // The checked refusal can arrive before the checking queue becomes idle.
      if (!editor.techniqueAvailable()) return;
      if (!editor.canSetTechnique(gesture)) {
        retire();
        return;
      }
      if (button.matches(":disabled")) return;
      retire();
      button.focus({ preventScroll: true });
    };
    techniqueFocus.current?.retire();
    techniqueFocus.current = { restore, retire };
    doc.addEventListener("pointerdown", retire, true);
    void done.then(() => {
      firstCheckFinished = true;
      restore();
    }, retire);
  };

  useLayoutEffect(() => {
    if (projectReady) techniqueFocus.current?.restore();
    else techniqueFocus.current?.retire();
  });

  const captureStructurePlacement = (source: EditorState, stillActive: () => boolean): StructurePlacement | null => {
    const check = structurePlacement.current;
    if (!check?.(source)) return null;
    return (live) =>
      stillActive() &&
      live === source &&
      structurePlacement.current === check &&
      check(live) &&
      !chooserOpen(editor, live);
  };

  const guardCommand = (button: HTMLButtonElement) =>
    state &&
    commandReady &&
    state === editor.state() &&
    structureControlVisible(button) &&
    !scoreDialogOpen(editor, state) &&
    !document.querySelector('[role="menu"]');

  const runStructure = async (basis: StructureDraft, placed: StructurePlacement | null, owner: Editor) => {
    if (checkingStructure.current) return;
    checkingStructure.current = true;
    const restore = focusAfterEdit();
    setStructureFeedback({
      basis,
      editor: owner,
      phase: "pending",
      message: "Checking the score edit…",
      checking: placed === null,
    });
    let answer: TextEditResult;
    try {
      answer = placed ? await owner.applyStructure(basis, placed) : await owner.checkStructure(basis);
    } catch {
      answer = { kind: "uncertain", message: "The edit result is unknown. Check the same edit before continuing." };
    } finally {
      checkingStructure.current = false;
    }
    if (answer.kind === "uncertain") {
      setStructureFeedback({ basis, editor: owner, phase: "uncertain", message: answer.message });
      return;
    }
    owner.finishStructure(basis);
    if (answer.kind === "applied") {
      setStructureFeedback(null);
      restore(basis.session);
    } else {
      setStructureFeedback({ basis, editor: owner, phase: "failed", message: answer.message });
    }
  };

  const activateVoice = (voice: number, button: HTMLButtonElement) => {
    const source = state;
    if (!source || voice === source.page.voice || !guardCommand(button)) return;
    if (voiceNumbers(source).includes(voice)) {
      if (!editor.voiceAvailable() || !structurePlacement.current?.(source)) return;
      const restore = focusAfterEdit();
      void duringNavigation(() => editor.selectVoice(voice, source)).then((selected) => {
        if (selected) restore(source.page.score.session);
      });
      return;
    }
    const placed = captureStructurePlacement(source, activeInteraction());
    if (!placed || !editor.structureAvailable()) return;
    const basis = editor.beginStructure(source, { do: "addVoice", staff: source.page.staff, voice });
    if (basis) void runStructure(basis, placed, editor);
  };

  const openTrackActions = (button: HTMLButtonElement, entry: TrackMenu["entry"], matchesRow = () => true): boolean => {
    const source = state;
    if (!source || mapPointer.current || !guardCommand(button) || !editor.structureAvailable()) return false;
    if (entry === "add" && source.page.score.parts.length >= 8) return false;
    const stillActive = activeInteraction();
    const staff = source.page.staff;
    const part = activeTrack(source).part.part;
    const stillBound = () => matchesRow() && trackControlVisible(button);
    const placement = captureStructurePlacement(source, stillActive);
    if (!placement || !matchesRow()) return false;
    if (!trackControlVisible(button, entry === "row")) {
      if (entry === "row") setTrackActionNotice(source);
      return false;
    }
    setTrackActionNotice(null);
    const stillPlaced: StructurePlacement = (live) =>
      mapPointer.current === null &&
      placement(live) &&
      live.page.staff === staff &&
      activeTrack(live).part.part === part &&
      stillBound();
    setTrackMenu({ editor, source, button, entry, stillActive, stillBound, stillPlaced });
    return true;
  };

  const trackActionCurrent = (menu: TrackMenu) =>
    menu.editor === editor &&
    menu.stillPlaced(menu.source) &&
    !document.querySelector('dialog[open]:not(.track-actions-dialog), [role="menu"]');

  const acquireTrackAction = (menu: TrackMenu, action: StructureAction) =>
    trackActionCurrent(menu) ? editor.beginStructure(menu.source, action) : null;

  const closeTrackActions = (menu: TrackMenu) => {
    setTrackMenu((current) => (current === menu ? null : current));
  };

  const dismissTrackActions = (menu: TrackMenu, dialog: HTMLDialogElement) => {
    const focused = document.activeElement;
    if (dialog.isConnected && (focused === document.body || focused === menu.button || dialog.contains(focused))) {
      pendingTrackFocus.current = { menu, dialog, focus: activation.current.focus };
    }
    closeTrackActions(menu);
  };

  useLayoutEffect(() => {
    const pending = pendingTrackFocus.current;
    if (!pending || trackMenu === pending.menu) return;
    pendingTrackFocus.current = null;
    const { menu, dialog, focus } = pending;
    const focused = document.activeElement;
    if (
      trackMenu ||
      dialog.isConnected ||
      menu.editor !== editor ||
      !menu.stillActive() ||
      activation.current.focus !== focus ||
      editor.state() !== menu.source ||
      !document.hasFocus() ||
      scoreDialogOpen(editor, menu.source) ||
      document.querySelector('[role="menu"]') ||
      (focused !== document.body && focused !== menu.button && !dialog.contains(focused))
    )
      return;
    if (menu.stillBound()) {
      menu.button.focus({ preventScroll: true });
    } else {
      const toggle = document.getElementById(menu.entry === "inspector" ? "toggle-inspector" : "toggle-global");
      if (toggle && trackControlVisible(toggle)) toggle.focus({ preventScroll: true });
      else focusScore();
    }
  }, [editor, trackMenu]);

  const restoreFromTextDraft = useCallback(() => {
    const current = editor.state();
    if (current && !chooserOpen(editor, current)) focusScore();
  }, [editor]);
  const songInformationDisabled = importPanelOpen || editingBlocked || closeBlocked;
  const editSongInformation = () => {
    if (songInformationDisabled || navigationPending() || chooserOpen(editor, editor.state())) return;
    const draft = editor.beginSongInformation();
    if (draft) setSongDraft(draft);
  };

  const exportDisabled = structureBlocked || editingBlocked || trackMenu !== null || mapPointerHeld;
  const openScoreExport = (button: HTMLButtonElement) => {
    const live = editor.state();
    if (
      exportDisabled ||
      navigationPending() ||
      !live ||
      live !== state ||
      scoreDialogOpen(editor, live) ||
      document.querySelector('[role="menu"]')
    )
      return;
    const stillActive = activeInteraction();
    const basis = editor.beginScoreExport();
    if (basis) {
      exportOpener.current = { button, session: basis.session, stillActive };
    }
  };
  const restoreFromScoreExport = useCallback(
    (dialog: HTMLDialogElement) => {
      const opener = exportOpener.current;
      exportOpener.current = null;
      if (!opener) return;
      const focus = activation.current.focus;
      queueMicrotask(() => {
        const live = editor.state();
        const focused = document.activeElement;
        if (
          !opener.stillActive() ||
          focus !== activation.current.focus ||
          !document.hasFocus() ||
          live?.page.score.session !== opener.session ||
          scoreDialogOpen(editor, live) ||
          (focused !== document.body && focused !== opener.button && !dialog.contains(focused))
        )
          return;
        if (!opener.button.disabled && structureControlVisible(opener.button)) {
          opener.button.focus({ preventScroll: true });
        } else {
          focusScore();
        }
      });
    },
    [editor],
  );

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

  const canEditBend = !!state && bendReady === state && bendAvailable && !structureBlocked && !trackMenu;
  const editBend = () => {
    if (!canEditBend || state !== editor.state() || scoreDialogOpen(editor, state)) return;
    const stillActive = activeInteraction();
    const focus = document.activeElement;
    const basis = editor.beginBend(state, (live) => stillActive() && bendPlacement.current?.(live, true) === true);
    if (basis) setBendDraft({ basis, editor, stillActive, focus });
  };
  const restoreFromBend = useCallback(
    (applied: boolean) => {
      if (!bendDraft) return;
      const { basis, editor, stillActive, focus } = bendDraft;
      queueMicrotask(() => {
        const live = editor.state();
        if (!stillActive() || !live || live.page.score.session !== basis.session || scoreDialogOpen(editor, live))
          return;
        if (!applied && focus instanceof HTMLElement && focus.isConnected && !focus.matches(":disabled"))
          focus.focus({ preventScroll: true });
        else focusScore();
      });
    },
    [bendDraft],
  );

  const barEditOpen = barContextDraft !== null || repeatDraft !== null;
  const canOpenBarEdit =
    !!state &&
    state === barContextReady &&
    !barEditOpen &&
    !structureBlocked &&
    !trackMenu &&
    !sectionBlocked &&
    !mapPointerHeld;
  const canEditBarContext = canOpenBarEdit && barContextAvailable;
  const canEditRepeat = canOpenBarEdit && repeatAvailable;
  const editBarContext = (kind: BarContextKind) => {
    if (
      !canEditBarContext ||
      state !== editor.state() ||
      scoreDialogOpen(editor, state) ||
      document.querySelector('[role="menu"]')
    )
      return;
    const stillActive = activeInteraction();
    const focus = document.activeElement;
    const basis = editor.beginBarContext(
      state,
      kind,
      (live) => stillActive() && barContextPlacement.current?.(live, true) === true,
    );
    if (!basis) return;
    const { part } = activeTrack(state);
    const staff = part.staves.findIndex(({ staff }) => staff === state.page.staff) + 1;
    const track = activeTrackName(state) + (kind !== "meter" && part.staves.length > 1 ? ` · Staff ${staff}` : "");
    setBarContextDraft({ basis, editor, track, stillActive, focus });
  };
  const editRepeat = (tool: RepeatTool) => {
    if (
      !canEditRepeat ||
      state !== editor.state() ||
      scoreDialogOpen(editor, state) ||
      document.querySelector('[role="menu"]')
    )
      return;
    const stillActive = activeInteraction();
    const focus = document.activeElement;
    const basis = editor.beginRepeat(
      state,
      tool,
      (live) => stillActive() && barContextPlacement.current?.(live, true) === true,
    );
    if (basis) setRepeatDraft({ basis, editor, stillActive, focus });
  };
  const barEditDraft = barContextDraft ?? repeatDraft;
  const restoreFromBarEdit = useCallback(
    (applied: boolean, dialog: HTMLDialogElement) => {
      if (!barEditDraft) return;
      const { basis, editor, stillActive, focus } = barEditDraft;
      const focusVersion = activation.current.focus;
      queueMicrotask(() => {
        const live = editor.state();
        const focused = document.activeElement;
        if (
          !stillActive() ||
          !live ||
          !document.hasFocus() ||
          focusVersion !== activation.current.focus ||
          live.page.score.session !== basis.session ||
          scoreDialogOpen(editor, live) ||
          (focused !== focus && focused !== document.body && !dialog.contains(focused))
        )
          return;
        if (
          !applied &&
          focus instanceof HTMLElement &&
          focus.isConnected &&
          !focus.matches(":disabled") &&
          !focus.closest("[inert]")
        )
          focus.focus({ preventScroll: true });
        else focusScore();
      });
    },
    [barEditDraft],
  );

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
  const trackInstrument = state && activeTrack(state).part.instrument;
  const bass = trackInstrument?.kind === "fretted" && isStandardBass(trackInstrument) ? trackInstrument : null;
  const inspectorTuning = tuningTarget?.instrument ?? bass;
  const showCapo = state && capoTarget(state);
  const capoBlocked = sectionBlocked || !capoAvailable || !commandReady;
  const editSetup = (button: HTMLButtonElement, mode: TuningDraft["mode"]) => {
    if (!state || state !== editor.state() || scoreDialogOpen(editor, state) || !tuningPainted()) return;
    if (mode === "capo" && (capoBlocked || !guardCommand(button) || !structurePlacement.current?.(state))) return;
    const draft = mode === "capo" ? editor.beginCapo(state) : editor.beginTuning(state);
    if (!draft) return;
    const clock = activation.current;
    const ticket = clock.ticket;
    const documentActivation = desk?.state().activation;
    tuningOpener.current = {
      button,
      basis: draft,
      source: state,
      editor,
      stillActive: () =>
        clock === activation.current && clock.ticket === ticket && desk?.state().activation === documentActivation,
    };
    setTuningDraft(draft);
  };
  const editTuning = (button: HTMLButtonElement) => editSetup(button, "tuning");
  const restoreFromTuning = useCallback(
    (outcome?: "capo-applied") => {
      const opener = tuningOpener.current;
      if (!opener || opener.basis !== tuningDraft) return;
      const { button, basis, editor, source } = opener;
      const current = editor.state();
      if (basis.mode === "tuning") {
        tuningOpener.current = null;
        if (!opener.stillActive() || !current || current.page.score.session !== basis.session) return;
        if (button.isConnected) button.focus({ preventScroll: true });
        else if (!chooserOpen(editor, current)) focusScore();
        return;
      }

      const checkedScore = current?.page.score;
      const clock = activation.current;
      const focus = clock.focus;
      // WebKit can keep the closing dialog's input focused until it is removed.
      queueMicrotask(() => {
        if (tuningOpener.current !== opener) return;
        tuningOpener.current = null;
        const live = editor.state();
        const focused = document.activeElement;
        if (
          !opener.stillActive() ||
          clock.focus !== focus ||
          !document.hasFocus() ||
          (focused !== document.body && focused !== button) ||
          !live ||
          live.page.score !== checkedScore ||
          live.page.score.session !== basis.session ||
          scoreDialogOpen(editor, live) ||
          live.page.staff !== source.page.staff ||
          live.page.voice !== source.page.voice ||
          capoTarget(live)?.part !== basis.part
        )
          return;
        if (outcome === "capo-applied") focusScore();
        else if (live.page.score.revision === basis.revision && structureControlVisible(button)) {
          button.focus({ preventScroll: true });
        }
      });
    },
    [tuningDraft],
  );

  const navigate = async (gesture: Gesture) => {
    if (revealHiddenDraft.current?.()) return;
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
    if (gesture.do === "tie" || gesture.do === "transition") {
      const drawing = inputGate.current;
      const placed = (target: EditorState) =>
        drawing !== null && inputGate.current === drawing && !chooserOpen(editor, target) && drawing(target, gesture);
      const ready =
        gesture.do === "tie"
          ? tieReady === live && editor.tieAvailable()
          : transitionReady === live && editor.transitionAvailable();
      if (live !== state || !ready || importPanelOpen || !placed(live)) return Promise.resolve();
      const done = editor.perform(gesture, live.page.score, placed);
      focusScore();
      return done;
    }
    return leavesWindow(live, gesture) ? navigate(gesture) : editor.perform(gesture, live.page.score);
  };
  const goToBar = (bar: number) => navigate({ do: "goto", bar });

  useEffect(() => {
    const changed = () => {
      activation.current.focus += 1;
      techniqueFocus.current?.retire();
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
    if (structureBusy || trackMenu || revealHiddenDraft.current?.()) return;
    editor.setFollowing(false);
    const source = state.page.score;
    const clock = activation.current;
    const origin = document.activeElement;
    const focus = clock.focus;
    const ticket = ++clock.ticket;
    const documentActivation = desk?.state().activation;
    void duringNavigation(() =>
      point ? editor.goToMeasure(point, source, staff) : editor.selectTrack(staff, source),
    ).then((ok) => {
      const live = editor.state();
      if (
        ok &&
        clock.ticket === ticket &&
        desk?.state().activation === documentActivation &&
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
  useEffect(() => {
    if (!desk) start();
  }, [desk, start]);
  useEffect(() => () => editor.stopPlayback(), [editor]);

  const percent = SIZES[size] ?? 100;

  // The zoom shortcut applies to the visible score.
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
  }, [setSize]);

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
    if (closeBlocked) return;
    const live = editor.state();
    if (!live || !inputGate.current?.(live, { do: gesture })) return;
    editor.setFollowing(false);
    void editor.perform({ do: gesture });
  };
  const onPalettePassage = (kind: PassageTechnique) => {
    const live = editor.state();
    if (
      !live ||
      live !== state ||
      live.range?.kind !== "beats" ||
      closeBlocked ||
      importPanelOpen ||
      scoreDialogOpen(editor, live)
    ) {
      return;
    }
    const placed = passagePlacement(passageDrawing, editor, live);
    if (!placed(live) || !editor.canPassage(kind)) return;
    void editor.passage(kind, placed);
    focusScore();
  };
  const onPaletteInput = (gesture: Gesture, keyboardButton?: HTMLButtonElement) => {
    if (closeBlocked) return;
    const live = editor.state();
    if (gesture.do === "tie" || gesture.do === "transition") {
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
      const local = gesture.do === "setArticulation" && isLocalFrettedTechnique(gesture.articulation);
      const stillActive = activeInteraction();
      const drawing = inputGate.current;
      const placed = (target: EditorState) =>
        (!local || (target === live && stillActive() && inputGate.current === drawing)) &&
        !chooserOpen(editor, target) &&
        !!inputGate.current?.(target, gesture);
      if (
        !live ||
        (local ? localTechniqueReady !== live || live !== state || importPanelOpen : techniqueReady !== live) ||
        !editor.canSetTechnique(gesture) ||
        !placed(live)
      )
        return;
      const done = editor.perform(gesture, live.page.score, placed);
      focusScore();
      if (local && keyboardButton) keepRefusedTechniqueFocus(keyboardButton, live, gesture, done);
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
      inert={documents?.view.closing || documents?.view.checkingClose || undefined}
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
            passageDrawing={passageDrawing}
            captureActivation={activeInteraction}
            focusScore={focusScore}
            // A notice or confirmation leaves the passage in place. Keep the menu trigger focusable.
            passageReady={Boolean(state && passageReady && samePassagePlacement(state, passageReady))}
            editingBlocked={barActionsBlocked}
            blocked={closeBlocked || importPanelOpen}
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
                songDraft ||
                  scoreExport ||
                  sectionDraft ||
                  tuningDraft ||
                  bendDraft ||
                  importPanelOpen ||
                  chooserOpen(editor, state),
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
            <Tool label="Fixed page width" pressed={fixedPage} onUse={toggleFixedPage}>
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
                closeBlocked ||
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
              disabled={closeBlocked || editingBlocked || !state?.page.canRedo}
              onUse={() => history("redo")}
            >
              <Icon name="redo" />
            </Tool>
            {state?.page.undoHistoryTruncated && <span role="status">Older edits reached the 64-edit Undo limit.</span>}
          </fieldset>
        </div>
        <Transport editor={editor} state={state} onNavigate={navigate} />
      </header>
      <DocumentStrip
        editor={editor}
        state={state}
        activateTrack={!inspector && !global ? activateTrack : undefined}
        onImportPanelChange={setImportPanelOpen}
        importPanelOpen={importPanelOpen}
        cancelImport={cancelImport}
        restoreNavigationBlocked={() =>
          navigationPending() || mapPointer.current !== null || context !== null || trackMenu !== null
        }
        documents={documents}
        draftingText={
          songDraft !== null ||
          scoreExport !== null ||
          sectionDraft !== null ||
          tuningDraft !== null ||
          bendDraft !== null ||
          barEditOpen ||
          structureBusy
        }
      />
      {state && palette && (
        <Palette
          editor={editor}
          beatBlocked={beatBlocked}
          passageReady={!closeBlocked && !importPanelOpen && passageReady === state && passageTechniquesReady}
          onPassage={onPalettePassage}
          state={state}
          techniqueReady={!closeBlocked && techniqueAvailable && techniqueReady === state && !importPanelOpen}
          localTechniqueReady={!closeBlocked && techniqueAvailable && localTechniqueReady === state && !importPanelOpen}
          tieReady={!closeBlocked && tieAvailable && tieReady === state && !importPanelOpen}
          transitionReady={!closeBlocked && transitionAvailable && transitionReady === state && !importPanelOpen}
          dynamicAttackReady={!closeBlocked && dynamicReady?.state === state && dynamicReady.attack && !importPanelOpen}
          dynamicBarReady={!closeBlocked && dynamicReady?.state === state && dynamicReady.bar && !importPanelOpen}
          editingBlocked={editingBlocked || closeBlocked}
          {...(!sectionBlocked && { onEditSection: editSection })}
          {...(canEditBend && { onEditBend: editBend })}
          {...(canEditBarContext && { onEditBarContext: editBarContext })}
          {...(canEditRepeat && { onEditRepeat: editRepeat })}
          voiceReady={commandReady && voiceAvailable}
          addVoiceReady={commandReady && structureAvailable}
          canAddVoice={showTrackActions}
          onVoice={activateVoice}
          onUse={onPaletteInput}
        />
      )}
      <main>
        {state && (
          <Score
            key={active?.id}
            editor={editor}
            documentView={active?.view}
            focusOnMount={documents?.view.focusScore}
            state={state}
            scale={(NORMAL_SCALE * percent) / 100}
            fixedPageWidth={fixedPage ? (FIXED_PAGE_WIDTH * percent) / 100 : null}
            createRenderer={createRenderer}
            onMeasureContext={setContext}
            drawingGate={drawingGate}
            structurePlacement={structurePlacement}
            bendPlacement={bendPlacement}
            barContextPlacement={barContextPlacement}
            barContextOpen={barEditOpen}
            onStructureReady={onStructureReady}
            onBendReady={setBendReady}
            onBarContextReady={setBarContextReady}
            passageDrawing={passageDrawing}
            inputGate={inputGate}
            revealHiddenDraft={revealHiddenDraft}
            onTieReady={setTieReady}
            onTransitionReady={setTransitionReady}
            onTechniqueReady={setTechniqueReady}
            onLocalTechniqueReady={setLocalTechniqueReady}
            onPassageReady={setPassageReady}
            onDynamicReady={onDynamicReady}
            onEditingBlocked={setEditingBlocked}
            onBarActionsBlocked={setBarActionsBlocked}
            navigationPending={navigationPending}
            navigationVersion={navigationVersion}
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
        {state && trackActionNotice === state && (
          <div className="document-feedback" role="alert">
            Scroll the track into view and reopen Track actions.
          </div>
        )}
        {structureFeedback?.editor === editor && (
          <div className="document-feedback structure-feedback">
            <span role={structureFeedback.phase === "failed" ? "alert" : "status"}>{structureFeedback.message}</span>
            {(structureFeedback.phase === "uncertain" || structureFeedback.phase === "pending") && (
              <button
                type="button"
                hidden={structureFeedback.phase === "pending" && !structureFeedback.checking}
                aria-disabled={structureFeedback.phase === "pending"}
                onKeyDown={ignoreRepeatedActivation}
                onClick={() => {
                  if (structureFeedback.phase === "uncertain")
                    void runStructure(structureFeedback.basis, null, structureFeedback.editor);
                }}
              >
                Check edit result
              </button>
            )}
            {structureFeedback.phase === "failed" && (
              <button type="button" onClick={() => setStructureFeedback(null)}>
                Dismiss
              </button>
            )}
          </div>
        )}
        {documents?.view.error && (
          <div className="document-feedback" role="alert">
            {documents.view.error}
            {documents.view.checkingOpen && (
              <button type="button" onClick={() => void desk?.retryOpen()}>
                Check Open result
              </button>
            )}
            {!state && !documents.view.checkingOpen && !documents.view.opening && (
              <button type="button" onClick={() => void desk?.open()}>
                Try again
              </button>
            )}
          </div>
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
          trackActions={
            showTrackActions && (
              <TrackActionOpener
                label="Track actions"
                disabled={trackActionsDisabled}
                expanded={trackMenu?.button ?? null}
                open={(button) => openTrackActions(button, "inspector")}
              />
            )
          }
          setupControls={
            <>
              {inspectorTuning && (
                <TrackTuning
                  key={`${state.page.score.session}:${state.page.staff}`}
                  editor={editor}
                  disabled={sectionBlocked || (bass !== null && !commandPlaced)}
                  startDisabled={bass !== null && !commandReady}
                  strings={inspectorTuning.strings}
                  {...(tuningTarget && { onEdit: editTuning })}
                  availableNow={bass ? editor.bassAuditionAvailable : editor.tuningAvailable}
                  stillPainted={(button) =>
                    state === editor.state() &&
                    tuningPainted() &&
                    (!bass || (!!guardCommand(button) && !!structurePlacement.current?.(state)))
                  }
                />
              )}
              {showCapo && (
                <button
                  type="button"
                  className="edit-capo"
                  aria-disabled={capoBlocked}
                  onClick={(event) => {
                    if (!capoBlocked) editSetup(event.currentTarget, "capo");
                  }}
                >
                  Edit capo
                </button>
              )}
            </>
          }
          songInformation={
            <>
              <SongInformation
                editor={editor}
                metadata={state.page.songMetadata}
                onEdit={editSongInformation}
                editDisabled={songInformationDisabled}
              />
              <div className="score-export-action">
                <button
                  type="button"
                  aria-haspopup="dialog"
                  disabled={exportDisabled || scoreExportBlock !== null}
                  title={scoreExportBlock ?? undefined}
                  onClick={(event) => openScoreExport(event.currentTarget)}
                >
                  Export score…
                </button>
              </div>
            </>
          }
        />
      )}
      {state && global && (
        <GlobalView
          key={state.page.score.session}
          overview={editor.overview}
          editor={editor}
          state={state}
          focusScore={focusScore}
          activateTrack={activateTrack}
          goToBar={goToBar}
          onMapPointerChanged={onMapPointerChanged}
          trackActions={
            showTrackActions
              ? {
                  disabled: trackActionsDisabled,
                  expanded: trackMenu?.button ?? null,
                  open: openTrackActions,
                }
              : null
          }
        />
      )}
      <footer className="bar">
        {state && <Position key={state.page.score.session} goToBar={goToBar} state={state} />}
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
      {scoreExport && (
        <ScoreExportDialog
          editor={editor}
          state={scoreExport}
          navigationRefused={exportRefusal === scoreExport.basis}
          restoreFocus={restoreFromScoreExport}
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
          stillPainted={() =>
            tuningPainted() && (tuningDraft.mode !== "capo" || Boolean(state && structurePlacement.current?.(state)))
          }
          onClose={() => setTuningDraft(null)}
          restoreFocus={restoreFromTuning}
        />
      )}
      {bendDraft && (
        <BendDialog
          editor={bendDraft.editor}
          basis={bendDraft.basis}
          stillPlaced={(live) =>
            bendDraft.stillActive() && bendDraft.editor === editor && bendPlacement.current?.(live, false) === true
          }
          onClose={() => setBendDraft(null)}
          restoreFocus={restoreFromBend}
        />
      )}
      {barContextDraft && (
        <BarContextDialog
          editor={barContextDraft.editor}
          basis={barContextDraft.basis}
          track={barContextDraft.track}
          stillPlaced={(live) =>
            barContextDraft.stillActive() &&
            barContextDraft.editor === editor &&
            !structureBlocked &&
            !chooserOpen(editor, live) &&
            barContextPlacement.current?.(live, false) === true
          }
          onClose={() => setBarContextDraft(null)}
          restoreFocus={restoreFromBarEdit}
        />
      )}
      {repeatDraft && (
        <RepeatDialog
          editor={repeatDraft.editor}
          basis={repeatDraft.basis}
          placed={Boolean(
            state &&
              state === barContextReady &&
              repeatDraft.stillActive() &&
              repeatDraft.editor === editor &&
              !structureBlocked &&
              state.page.score.session === repeatDraft.basis.session &&
              state.page.score.revision === repeatDraft.basis.revision &&
              state.page.staff === repeatDraft.basis.staff &&
              state.page.voice === repeatDraft.basis.voice &&
              currentStop(state).measure === repeatDraft.basis.measure,
          )}
          stillPlaced={(live) =>
            repeatDraft.stillActive() &&
            repeatDraft.editor === editor &&
            !structureBlocked &&
            !chooserOpen(editor, live) &&
            barContextPlacement.current?.(live, false) === true
          }
          onClose={() => setRepeatDraft(null)}
          restoreFocus={restoreFromBarEdit}
        />
      )}
      {trackMenu?.editor === editor && (
        <TrackActionsDialog
          editor={editor}
          source={trackMenu.source}
          entry={trackMenu.entry}
          acquire={(action) => acquireTrackAction(trackMenu, action)}
          canConfirm={() => trackActionCurrent(trackMenu)}
          onDismiss={(dialog) => dismissTrackActions(trackMenu, dialog)}
          onApply={(basis) => {
            closeTrackActions(trackMenu);
            void runStructure(basis, trackMenu.stillPlaced, editor);
          }}
        />
      )}
      {state?.barDecision && !editor.project().prompt && (
        <BarDecision
          editor={editor}
          decision={state.barDecision}
          allTracks={allTracks}
          passageDrawing={passageDrawing}
        />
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
        {state.barNotice && <span className="bar-notice">{state.barNotice}</span>}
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
  passageDrawing,
}: {
  readonly editor: Editor;
  readonly decision: NonNullable<EditorState["barDecision"]>;
  readonly allTracks: boolean;
  readonly passageDrawing: RefObject<PassageDrawing | null>;
}) {
  const [shown, setShown] = useState({ decision, generation: 0 });
  if (shown.decision !== decision) setShown({ decision, generation: shown.generation + 1 });
  const pasteBeats = decision.command === "pasteBeats";
  const paste = decision.command !== "delete";
  function resolve(accept: boolean) {
    void editor.resolveBars(accept, decision);
  }
  return (
    <ProjectDialog
      key={shown.generation}
      restoreFocus
      title={
        pasteBeats
          ? "Replace selected beats?"
          : paste
            ? `Replace bar contents${allTracks ? " on all tracks" : ""}?`
            : `Delete selected bars${allTracks ? " on all tracks" : ""}?`
      }
      cancel={() => resolve(false)}
      actions={
        <button
          type="button"
          onClick={(event) => {
            // Remove the modal backdrop before verifying the destination is still visible.
            if (pasteBeats) {
              event.currentTarget.closest("dialog")?.close();
              void withPassageRecoveryFocus(editor, passageDrawing, (onRetryReady) =>
                editor.resolveBars(true, decision, onRetryReady),
              );
            } else {
              resolve(true);
            }
          }}
        >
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
  importPanelOpen,
  cancelImport,
  restoreNavigationBlocked,
  documents,
  draftingText,
}: {
  readonly editor: Editor;
  readonly state: EditorState | null;
  readonly activateTrack: ActivateTrack | undefined;
  readonly onImportPanelChange: (open: boolean) => void;
  readonly importPanelOpen: boolean;
  readonly cancelImport: MutableRefObject<(() => boolean) | null>;
  readonly restoreNavigationBlocked: () => boolean;
  readonly documents: Documents | undefined;
  readonly draftingText: boolean;
}) {
  const byPointer = useRef(false);
  const importRestoreBlocked = useRef<(() => boolean) | null>(null);
  const tabRestoreDrag = useRef<(() => boolean) | null>(null);
  const canRestoreInWindow = () =>
    !draftingText &&
    !importPanelOpen &&
    !importRestoreBlocked.current?.() &&
    !tabRestoreDrag.current?.() &&
    !restoreNavigationBlocked();
  const flow = useSyncExternalStore(editor.subscribe, editor.project);
  const id = documents?.view.active?.id;
  const desk = documents?.desk;
  const checkingOpen = documents?.view.opening || documents?.view.checkingOpen;
  const closing = documents?.view.closing || documents?.view.checkingClose || documents?.view.prompt;
  const tabsDisabled = Boolean(
    checkingOpen ||
      closing ||
      flow.busy ||
      flow.status === "retryRestore" ||
      flow.prompt ||
      flow.openRetryId ||
      draftingText ||
      importPanelOpen,
  );
  const project = state?.page.project;
  const defaultTitle = project
    ? `Project ${project.id}`
    : state?.score === "imported"
      ? "Imported score"
      : (SCORES.find(({ choice }) => choice === state?.score)?.tab ?? "Opening score…");
  const title = state?.page.songMetadata?.title || defaultTitle;
  return (
    <section className="document-strip" data-tabbed={desk ? true : undefined} aria-label="Score document">
      {documents ? (
        <DocumentTabs
          items={documents.view.items}
          active={id ?? ""}
          disabled={tabsDisabled}
          restoreDrag={tabRestoreDrag}
          onSelect={(target) => {
            const focused = document.activeElement;
            const onTab = focused?.getAttribute("data-document") === target;
            const selected = documents.desk.select(target, !onTab);
            if (!selected && onTab) {
              focused
                ?.closest('[role="tablist"]')
                ?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')
                ?.focus({ preventScroll: true });
            }
          }}
          onNew={() => documents.restoreFocusAfter(() => documents.desk.open())}
          onClose={(target) => void documents.desk.requestClose(target)}
          onCloseAll={() => void documents.desk.requestClose(null)}
          onSave={(target) => documents.restoreFocusAfter(() => documents.desk.save(target))}
          onMove={(target, before) => documents.desk.move(target, before)}
        />
      ) : (
        <div className="document-tab" aria-current="page" title={title}>
          <Icon name="document" />
          <span dir="auto">{title}</span>
        </div>
      )}
      <span className="select">
        <select
          aria-label="Open a score"
          value={desk ? "" : (state?.score ?? "guitar")}
          aria-disabled={tabsDisabled || undefined}
          onPointerDown={(event) => {
            if (tabsDisabled) event.preventDefault();
            byPointer.current = true;
          }}
          onKeyDown={(event) => {
            if (tabsDisabled && event.key !== "Tab" && event.key !== "Escape") event.preventDefault();
            byPointer.current = false;
          }}
          onChange={(event) => {
            if (tabsDisabled) return;
            const choice = event.target.value as ScoreChoice;
            if (desk) {
              if (!tabsDisabled && choice) void desk.open(choice, byPointer.current);
            } else {
              void editor.open(choice).catch(() => {});
              if (byPointer.current) focusScore();
            }
          }}
        >
          {desk && (
            <option value="" disabled>
              Examples
            </option>
          )}
          {SCORES.map(({ choice, title: option }) => (
            <option key={choice} value={choice}>
              {option}
            </option>
          ))}
          {!desk && state?.score === "imported" && (
            <option value="imported" disabled>
              Imported score
            </option>
          )}
          {!desk && state?.score === "project" && (
            <option value="project" disabled>
              Project score
            </option>
          )}
        </select>
      </span>
      {editor.imports && (
        <ImportScore
          key={desk ? `import-${id ?? "empty"}` : undefined}
          tabbed={Boolean(desk)}
          cancelForNativeClose={desk ? cancelImport : undefined}
          restoreBlocked={importRestoreBlocked}
          editor={editor}
          port={editor.imports}
          ready={
            state !== null &&
            !checkingOpen &&
            !draftingText &&
            flow.status !== "retryRestore" &&
            flow.status !== "restoreUnavailable"
          }
          session={state?.page.score.session}
          revision={state?.page.score.revision}
          managed={Boolean(project)}
          focusScore={focusScore}
          onPanelChange={onImportPanelChange}
        />
      )}
      <Projects
        key={desk ? `projects-${id ?? "empty"}` : undefined}
        editor={editor}
        desk={desk}
        {...(desk
          ? {
              documentActions: {
                close: () => {
                  if (id) void desk.requestClose(id);
                },
                save: () => {
                  if (id) documents?.restoreFocusAfter(() => desk.save(id));
                },
              },
            }
          : {})}
        project={project}
        ready={state !== null && !checkingOpen}
        focusScore={focusScore}
        draftingText={draftingText}
        canRestoreInWindow={canRestoreInWindow}
      />
      {state && activateTrack && <TrackButtons state={state} activateTrack={activateTrack} />}
      <SongFeedback editor={editor} />
    </section>
  );
}

/** Shows where the caret is. Another bar number moves it there. */
function Position({ goToBar, state }: { goToBar: (bar: number) => Promise<void>; state: EditorState }) {
  const { number } = currentStop(state);
  const field = useRef<HTMLInputElement>(null);
  const [draft, setDraft] = useState<{ bar: number; value: string } | null>(null);
  useLayoutEffect(() => {
    // A checked navigation can settle while the musician is already entering another bar.
    if (field.current === document.activeElement) return;
    setDraft((current) => (current?.bar === number ? current : null));
  }, [number]);

  return (
    <form
      className="position"
      onSubmit={(event) => {
        event.preventDefault();
        const bar = draft === null ? number : Number(draft.value.trim() || Number.NaN);
        setDraft(null);
        if (Number.isInteger(bar)) void goToBar(bar);
        focusScore();
      }}
    >
      {state.page.score.parts.length > 1 && <span className="current-track">{activeTrackName(state)} ·</span>}
      <div className="position-bar">
        <label>
          Bar{" "}
          <input
            ref={field}
            name="bar"
            value={draft?.value ?? number}
            onChange={(event) => setDraft({ bar: number, value: event.currentTarget.value })}
            onBlur={() => {
              if (draft && draft.bar !== number) setDraft(null);
            }}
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
