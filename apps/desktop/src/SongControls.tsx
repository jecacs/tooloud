import {
  type ReactNode,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { barTarget, currentStop, type Editor, type EditorState, type Gesture } from "./editor/editor.ts";
import { isMac, isSaveShortcut } from "./editor/keys.ts";
import { SavedVersionsPanel } from "./editor/SavedVersionsPanel.tsx";
import type { RestoreConfirmation, RestoreSelection, SavedVersions } from "./editor/saved-versions.ts";
import type { PlaybackCursor, PlaybackTime } from "./playback/player.ts";
import { PREVIEW_SPEEDS } from "./playback/practice.ts";
import type { ProjectStatus } from "./session/protocol.ts";
import type { DeskState, DocumentDesk } from "./workspace/DocumentDesk.ts";
import { command, Tool } from "./workspace/Frame.tsx";
import { Icon } from "./workspace/Icons.tsx";
import { activeTrack, playingBar, trackName } from "./workspace/overview.ts";
import { PracticeTools } from "./workspace/PracticeTools.tsx";

function previewTime(cursor: PlaybackCursor | undefined, time: PlaybackTime | undefined): string | undefined {
  const position = time ?? (cursor?.timing && { ...cursor.timing, frame: cursor.frame });
  if (!position) return undefined;
  const { rate, endFrame, frame } = position;
  const format = (frame: number) => {
    const tenths = Math.floor((frame * 10) / rate);
    const minutes = String(Math.floor(tenths / 600)).padStart(2, "0");
    const seconds = String(Math.floor(tenths / 10) % 60).padStart(2, "0");
    return `${minutes}:${seconds}.${tenths % 10}`;
  };
  return `${format(frame)} / ${format(endFrame)}`;
}

export function Transport({
  editor,
  state,
  onNavigate,
}: {
  readonly editor: Editor;
  readonly state: EditorState | null;
  readonly onNavigate: (gesture: Gesture) => Promise<void>;
}) {
  const playback = useSyncExternalStore(editor.subscribePlayback, editor.playback);
  const { phase, cursor, progress, loop, loopTarget, speed, compatibility, countIn, metronome } = playback;
  const { countBeat, countTotal, countMeter } = playback;
  const counting = countBeat !== undefined;
  const follow = useSyncExternalStore(editor.subscribeFollow, () => editor.follow());
  const following = follow?.enabled ?? false;
  const canFollow = useSyncExternalStore(editor.subscribeFollowAvailability, editor.followAvailable);
  const beatBlocked = useSyncExternalStore(editor.subscribeBeatAvailability, editor.beatCommandsBlocked);
  const target = loopTarget ?? (state ? barTarget(state) : null);
  const multipleBars = target && target.from.number !== target.to.number;
  const loopBars = target && (multipleBars ? `${target.from.number}–${target.to.number}` : `${target.from.number}`);
  const loopLabel = multipleBars ? "Loop bars" : "Loop bar";
  const loopSource = target?.range ? "selected " : "";
  const loopHint = target
    ? `repeat ${loopSource}${multipleBars ? "bars" : "bar"} ${loopBars} across all tracks`
    : "repeat across all tracks";
  const active = phase === "playing" || phase === "starting";
  const caret = state ? currentStop(state) : null;
  const position = caret?.number;
  const previous = !position || position === 1;
  const first = previous && !state?.caret;
  const last = !state || position === state.page.score.measureCount;
  const score = state?.page.score;
  const track = state ? activeTrack(state) : null;
  const source = state && track ? trackName(track.part.instrument, state, track.index) : null;
  const allTracks = (score?.parts.length ?? 0) > 1;
  const loopScope = loop && loopBars ? loopBars : null;
  const scope = loopScope ? `Loop ${loopScope} · All tracks` : allTracks ? "MIDI · All tracks" : "MIDI preview";
  const bar = playingBar(playback);
  const performed = phase === "playing" ? playback.performed : undefined;
  const followScore = follow?.page?.score;
  const followedBar =
    !performed &&
    bar !== null &&
    followScore &&
    followScore.session === score?.session &&
    followScore.revision === score?.revision
      ? followScore.measures.find(({ number }) => number === bar)
      : undefined;
  const displayedBar = active ? bar : position;
  const meter = counting
    ? countMeter
    : performed
      ? performed.meter
      : (score?.measures.find(({ number }) => number === displayedBar) ?? followedBar)?.meter;
  const meterKnown = meter !== undefined;
  const meterLabel =
    meter === undefined ? "Meter unavailable" : meter === null ? "Unmetered" : `${meter.beats}/${meter.unit}`;
  const meterName = counting ? "Count-in meter" : "Meter";
  const tempo = performed?.quarterTempo ?? state?.page.constantQuarterTempo;
  const tempoLabel =
    tempo === undefined
      ? "Tempo unavailable"
      : tempo === null
        ? active
          ? "Authored tempo varies"
          : "Variable tempo"
        : `${active && !performed ? "Authored " : ""}♩ = ${tempo}`;
  const time = phase === "playing" ? previewTime(cursor, playback.time) : undefined;
  const positionLabel = phase === "starting" ? "Starting…" : `Bar ${displayedBar ?? "—"}`;
  return (
    <section className="transport" aria-label={allTracks ? "MIDI preview, all tracks" : "MIDI preview"}>
      <fieldset className="tools transport-tools" aria-label="Preview and bar navigation">
        <div className="preview-toolbar">
          <div className="preview-navigation">
            <Tool
              label="First bar"
              hint={`${command}Home`}
              disabled={first}
              onUse={() => void onNavigate({ do: "goto", bar: 1 })}
            >
              <Icon name="first" />
            </Tool>
            <Tool
              label="Previous bar"
              hint={`${command}←`}
              disabled={previous}
              onUse={() => void onNavigate({ do: "bar", by: -1 })}
            >
              <Icon name="previous" />
            </Tool>
            <Tool
              className="play"
              label={active ? "Stop MIDI preview" : "Play MIDI preview"}
              hint="Space when the score has focus"
              disabled={!state || (beatBlocked && !active)}
              {...(beatBlocked && { disabledReason: "Playback is unavailable for selected beats" })}
              onUse={() => editor.togglePlayback()}
            >
              <Icon name={active ? "stop" : "play"} />
            </Tool>
            <Tool
              label="Next bar"
              hint={`${command}→`}
              disabled={last}
              onUse={() => void onNavigate({ do: "bar", by: 1 })}
            >
              <Icon name="next" />
            </Tool>
          </div>
          {/* biome-ignore lint/a11y/useSemanticElements: Groups passive readout values. */}
          <div
            className="playback-position"
            data-active={active || undefined}
            data-counting={counting || undefined}
            role="group"
            aria-label="Preview display"
            data-track={track && track.index + 1}
          >
            <div className="preview-line preview-heading">
              <strong className="preview-source" title={source ?? undefined}>
                {source ?? "No score"}
              </strong>
              <span className="preview-scope" data-phase={phase} title={scope}>
                <span className="spoken">
                  {phase === "playing" ? "Playing. " : phase === "error" ? "Preview error. " : ""}
                </span>
                <span className="preview-scope-full">{scope}</span>
                <span className="preview-scope-short" aria-hidden="true">
                  {allTracks || loopScope ? "All tracks" : "MIDI"}
                </span>
              </span>
            </div>
            <PracticeTools
              key={score?.session}
              editor={editor}
              countIn={countIn}
              metronome={metronome}
              disabled={!state || active}
            />
            <div className="preview-line preview-details">
              <div className="preview-location">
                <div className="preview-coordinates">
                  <div className="playback-bar">
                    {counting ? (
                      <span role="status">{countBeat === 0 ? "Count-in…" : `Count ${countBeat} / ${countTotal}`}</span>
                    ) : (
                      positionLabel
                    )}
                    {allTracks && !active && caret && <span> · Beat {caret.beat}</span>}
                  </div>
                  {!allTracks && !active && caret && (
                    <span className="preview-beat">
                      <span aria-hidden="true">· </span>
                      <span>Beat {caret.beat}</span>
                    </span>
                  )}
                </div>
                {score && phase !== "starting" && !counting && (
                  <span className="preview-length">of {score.measureCount}</span>
                )}
              </div>
              {loopScope && (
                <span className="preview-loop-short" aria-hidden="true" title={scope}>
                  <Icon name="loop" />
                  {loopScope}
                </span>
              )}
              {time && (
                <span className="preview-time">
                  <span className="spoken">Elapsed and total preview time </span>
                  <span>{time}</span>
                </span>
              )}
              <span className="preview-tempo" title={tempoLabel}>
                <span className="preview-tempo-full">{tempoLabel}</span>
                {counting && (
                  <span className="preview-tempo-short" aria-hidden="true">
                    {tempo ? `Score ${tempo}` : tempo === null ? "Varies" : "—"}
                  </span>
                )}
              </span>
              <span className="preview-meter" title={meterKnown ? `${meterName} ${meterLabel}` : meterLabel}>
                <span className="spoken">{meterKnown ? `${meterName} ` : meterLabel}</span>
                <span aria-hidden={!meterKnown || undefined}>{meterKnown ? meterLabel : "—"}</span>
              </span>
            </div>
            {compatibility && (
              <div
                className="preview-compatibility"
                title="This loop uses fixed frame lengths to preserve playable notes."
              >
                Compatibility timing
                <span className="spoken">. This loop uses fixed frame lengths to preserve playable notes.</span>
              </div>
            )}
            {!counting && <progress aria-label="Preview bar progress" max={1} value={progress} />}
          </div>
          <div className="preview-practice">
            <Tool
              label={loopLabel}
              hint={loopHint}
              pressed={loop}
              disabled={!state || active || beatBlocked}
              {...(beatBlocked && { disabledReason: "Loop is unavailable for selected beats" })}
              onUse={() => editor.toggleLoop()}
            >
              <Icon name="loop" />
            </Tool>
            <select
              aria-label="Preview speed"
              className="preview-speed"
              title="Preview speed"
              value={speed}
              disabled={!state || active}
              onChange={(event) => editor.setPreviewSpeed(Number(event.currentTarget.value))}
            >
              {PREVIEW_SPEEDS.map((percent) => (
                <option key={percent} value={percent}>
                  {percent}%
                </option>
              ))}
            </select>
            <Tool
              label="Follow playback"
              hint={following ? "Pause following and return to editing" : "Resume following the playing bar"}
              pressed={following}
              disabled={!active || (!following && !canFollow)}
              onUse={() => editor.setFollowing(!editor.follow()?.enabled)}
            >
              <svg viewBox="0 0 24 24" width="17" height="17" aria-hidden="true" focusable="false">
                <path d="M4.5 9V5h4m7 0h4v4m0 6v4h-4m-7 0h-4v-4" fill="none" stroke="currentColor" strokeWidth="1.7" />
                <circle cx="12" cy="12" r="2.25" fill="currentColor" />
              </svg>
            </Tool>
          </div>
        </div>
      </fieldset>
    </section>
  );
}

export function SongFeedback({ editor }: { editor: Editor }) {
  const project = useSyncExternalStore(editor.subscribe, editor.project);
  const message = useSyncExternalStore(editor.subscribePlayback, () => editor.playback().message);
  const error = [project.error ?? message, project.restoreHeadWarning?.message].filter(Boolean).join(" ");
  const text = error || project.notice?.text;
  if (!text) return null;
  const quiet = !error && project.notice?.quiet;
  return (
    <p className={quiet ? "spoken" : "song-feedback"} role={error ? "alert" : "status"}>
      {text}
    </p>
  );
}

interface ProjectProps {
  readonly editor: Editor;
  readonly project: ProjectStatus | null | undefined;
  readonly ready: boolean;
  readonly focusScore: () => void;
  readonly draftingText: boolean;
  readonly canRestoreInWindow: () => boolean;
  readonly documentActions?: { readonly close: () => void; readonly save: () => void };
  readonly desk?: DocumentDesk | undefined;
}

interface HistoryOpening {
  readonly session: string;
  readonly project: string;
  readonly activation: number | undefined;
  readonly opener: HTMLButtonElement;
}

interface RestoreOpening {
  readonly owner: HistoryOpening;
  readonly history: SavedVersions;
  readonly scope: string;
  readonly selection: RestoreSelection;
  readonly confirmation: RestoreConfirmation;
  readonly dirty: boolean;
  readonly returnFocus: () => HTMLButtonElement | null;
  focusOnDismiss: boolean;
}

const noDeskSubscription = () => () => {};
const noDeskState = () => null;
function historyDeskAvailable(desk: DeskState | null | undefined, editor: Editor): boolean {
  return (
    !desk ||
    (desk.active?.editor === editor &&
      !desk.opening &&
      !desk.checkingOpen &&
      !desk.closing &&
      !desk.checkingClose &&
      !desk.prompt)
  );
}

export function Projects({
  editor,
  project,
  ready,
  focusScore,
  draftingText,
  canRestoreInWindow,
  documentActions,
  desk,
}: ProjectProps) {
  const flow = useSyncExternalStore(editor.subscribe, editor.project);
  const scope = useSyncExternalStore(editor.subscribe, editor.savedVersionScope);
  const deskState = useSyncExternalStore(desk?.subscribe ?? noDeskSubscription, desk?.state ?? noDeskState);
  const [expanded, setExpanded] = useState(false);
  const [opening, setOpening] = useState<HistoryOpening | null>(null);
  const currentOpening = useRef<HistoryOpening | null>(null);
  const [restoring, setRestoring] = useState<RestoreOpening | null>(null);
  const currentRestore = useRef<RestoreOpening | null>(null);
  const restoreReady = useSyncExternalStore(editor.subscribeRestoreAvailability, editor.restoreAvailable);
  const historyId = useId();
  const trigger = useRef<HTMLButtonElement>(null);

  const sameOwner = useCallback(
    (opened: HistoryOpening) => {
      const page = editor.state()?.page;
      const live = desk?.state();
      return (
        page?.score.session === opened.session &&
        page.project?.id === opened.project &&
        live?.activation === opened.activation &&
        historyDeskAvailable(live, editor)
      );
    },
    [desk, editor],
  );

  const showingHistory = Boolean(expanded && opening && sameOwner(opening));
  const history = useMemo(() => {
    if (!opening || !showingHistory || !scope) return null;
    return editor.savedVersions(scope, () => currentOpening.current === opening && sameOwner(opening));
  }, [editor, opening, sameOwner, scope, showingHistory]);

  useLayoutEffect(() => {
    if (!opening) return;
    function retire() {
      if (currentOpening.current !== opening || !opening) return;
      if (!sameOwner(opening)) {
        currentOpening.current = null;
        history?.cancel();
        setOpening(null);
      } else if (history && !history.current()) {
        history.cancel();
      }
    }
    const stopEditor = editor.subscribe(retire);
    const stopDesk = desk?.subscribe(retire);
    retire();
    return () => {
      stopEditor();
      stopDesk?.();
    };
  }, [desk, editor, history, opening, sameOwner]);

  useLayoutEffect(() => () => editor.retireRestore(), [editor]);

  const restoreOpeningIsCurrent = useCallback(
    (opened: RestoreOpening) =>
      currentRestore.current === opened &&
      currentOpening.current === opened.owner &&
      opened.confirmation.current() &&
      sameOwner(opened.owner) &&
      editor.savedVersionScope() === opened.scope &&
      editor.restoreAvailable() &&
      canRestoreInWindow(),
    [editor, canRestoreInWindow, sameOwner],
  );

  const closeRestore = useCallback((opened: RestoreOpening, restoreFocus: boolean) => {
    if (currentRestore.current !== opened) return;
    opened.focusOnDismiss = restoreFocus;
    currentRestore.current = null;
    opened.confirmation.cancel();
    setRestoring(null);
  }, []);

  useLayoutEffect(() => {
    if (!restoring) return;
    const retire = () => {
      if (!restoreOpeningIsCurrent(restoring)) closeRestore(restoring, false);
    };
    const stopInput = editor.subscribeRestoreAvailability(retire);
    const stopDesk = desk?.subscribe(retire);
    const stopHistory = restoring.history.subscribe(retire);
    retire();
    return () => {
      stopInput();
      stopDesk?.();
      stopHistory();
    };
  }, [restoring, restoreOpeningIsCurrent, closeRestore, editor, desk]);

  function openRestore(selection: RestoreSelection, opener: HTMLButtonElement) {
    const owner = currentOpening.current;
    const page = editor.state()?.page;
    if (
      currentRestore.current ||
      !owner ||
      !sameOwner(owner) ||
      !page?.project ||
      !scope ||
      editor.savedVersionScope() !== scope ||
      !editor.restoreAvailable() ||
      !canRestoreInWindow()
    ) {
      return;
    }
    const confirmation = history?.prepareRestore(selection);
    if (!history || !confirmation) return;
    const opened: RestoreOpening = {
      owner,
      history,
      scope,
      selection,
      confirmation,
      dirty: page.project.dirty,
      focusOnDismiss: false,
      returnFocus: () =>
        opened.focusOnDismiss && sameOwner(owner) && history.current() && opener.isConnected ? opener : null,
    };
    currentRestore.current = opened;
    setRestoring(opened);
  }

  function confirmRestore(opened: RestoreOpening) {
    if (!restoreOpeningIsCurrent(opened)) {
      closeRestore(opened, false);
      return;
    }
    opened.confirmation.confirm((selection) => {
      void editor.restoreSavedVersion(opened.scope, selection, () => sameOwner(opened.owner));
      closeRestore(opened, false);
      closeHistory(false);
    });
  }

  const canOpenHistory = Boolean(ready && scope && historyDeskAvailable(deskState, editor));

  function closeHistory(restoreFocus: boolean) {
    const opened = currentOpening.current;
    if (!opened) return;
    currentOpening.current = null;
    history?.cancel();
    setOpening(null);
    if (!restoreFocus || !sameOwner(opened) || !opened.opener.isConnected) return;
    const library = opened.opener.closest<HTMLElement>(".project-panel");
    if (!library) return;

    // Reveal the opener within the library without scrolling the score or window.
    const top = library.getBoundingClientRect().top + library.clientTop;
    const bounds = opened.opener.getBoundingClientRect();
    const above = bounds.top - top;
    const below = bounds.bottom - (top + library.clientHeight);
    if (above < 0) library.scrollTop += Math.floor(above);
    else if (below > 0) library.scrollTop += Math.ceil(below);
    opened.opener.focus({ preventScroll: true });
  }

  function toggleHistory(button: HTMLButtonElement) {
    if (currentOpening.current) {
      closeHistory(true);
      return;
    }
    const page = editor.state()?.page;
    if (!canOpenHistory || !page?.project || editor.savedVersionScope() !== scope) return;
    const opened = {
      session: page.score.session,
      project: page.project.id,
      activation: deskState?.activation,
      opener: button,
    };
    if (!sameOwner(opened)) return;
    currentOpening.current = opened;
    setOpening(opened);
  }

  const closeDocument = documentActions?.close;
  const saveDocument = documentActions?.save;

  const run = useCallback(
    (action: () => Promise<void>) => {
      const session = editor.state()?.page.score.session;
      void action().then(() => {
        if (editor.state()?.page.score.session !== session) {
          setExpanded(false);
          focusScore();
        }
      });
    },
    [editor, focusScore],
  );

  useEffect(() => {
    const nativeClose = () => {
      if (currentRestore.current) return;
      run(() => editor.closeProject());
    };
    const saveKey = (event: KeyboardEvent) => {
      const target = event.target;
      if (
        event.defaultPrevented ||
        !isSaveShortcut(event) ||
        (target instanceof Element &&
          target.closest(".project-panel, .project-dialog, .import-review, input, select, textarea, [contenteditable]"))
      ) {
        return;
      }
      event.preventDefault();
      if (!event.repeat) {
        if (saveDocument) saveDocument();
        else void editor.saveProject();
      }
    };
    if (!closeDocument) window.addEventListener("tooloud-close-request", nativeClose);
    window.addEventListener("keydown", saveKey);
    return () => {
      window.removeEventListener("tooloud-close-request", nativeClose);
      window.removeEventListener("keydown", saveKey);
    };
  }, [closeDocument, editor, run, saveDocument]);

  const { busy, ids, listing, openRetryId, prompt, status } = flow;
  const uncertain = status === "uncertain";
  const retry = status === "retrySave";
  const pendingRestore = status === "retryRestore";
  const lostRestore = status === "restoreUnavailable";
  const restoreNotice = flow.notice?.restore && !flow.error;
  const label = project ? `Project ${project.id}` : "Unsaved score";
  const detail = uncertain
    ? "Uncertain"
    : retry
      ? "Save unknown"
      : pendingRestore
        ? flow.restore === "checking"
          ? "Restoring"
          : "Restore unknown"
        : lostRestore
          ? "Unavailable"
          : project?.dirty
            ? "Edited"
            : project
              ? "Saved"
              : null;
  const summary = detail ? `${label} · ${detail}` : label;

  function closeLibrary() {
    closeHistory(false);
    setExpanded(false);
    const opener = trigger.current;
    if (opener?.isConnected && !opener.disabled && !opener.closest("[inert]")) {
      opener.focus({ preventScroll: true });
    } else if (!desk || desk.state().active?.editor === editor) {
      focusScore();
    }
  }

  function toggleLibrary() {
    if (expanded) {
      closeLibrary();
      return;
    }
    setExpanded(true);
    if (status === "ready") void editor.listProjects();
  }

  return (
    <section
      className="projects"
      aria-label="Projects"
      data-restore-state={
        pendingRestore
          ? "pending"
          : lostRestore
            ? "unavailable"
            : flow.restoreHeadWarning
              ? "stale-head"
              : restoreNotice
                ? "settled"
                : undefined
      }
    >
      {pendingRestore ? (
        <button
          type="button"
          className="save-project restore-check"
          title={flow.error ?? "Check the outcome of the same Restore"}
          disabled={busy || flow.restore !== "retry"}
          onClick={() => void editor.checkRestoreResult()}
        >
          Check Restore result
        </button>
      ) : lostRestore ? null : openRetryId ? (
        <button
          type="button"
          className="save-project"
          disabled={busy}
          onClick={() => run(() => editor.openProject(openRetryId))}
        >
          Check Project Open result
        </button>
      ) : uncertain ? (
        <button
          type="button"
          className="save-project"
          title="Release the project and preserve the work on disk for recovery"
          disabled={busy}
          onClick={() => (closeDocument ? closeDocument() : run(() => editor.leaveUncertainProject()))}
        >
          Leave for recovery
        </button>
      ) : (
        <button
          type="button"
          className="save-project"
          title={
            draftingText
              ? "Apply or cancel the open draft first"
              : retry
                ? "Check the outcome of the same Save"
                : isMac
                  ? "Save project (⌘S)"
                  : "Save project (Ctrl+S)"
          }
          aria-label={retry ? "Check Save result" : "Save project"}
          disabled={!ready || busy || draftingText}
          onPointerDown={(event) => event.preventDefault()}
          onClick={() => (saveDocument ? saveDocument() : void editor.saveProject())}
        >
          {retry ? "Check Save result" : "Save"}
        </button>
      )}
      <button
        ref={trigger}
        type="button"
        className="project-toggle"
        aria-label={`Project library, ${summary}`}
        aria-expanded={expanded}
        aria-controls="project-library"
        title={summary}
        disabled={!ready}
        onClick={toggleLibrary}
        onKeyDown={(event) => {
          if (expanded && event.key === "Escape") {
            event.preventDefault();
            if (currentOpening.current) closeHistory(true);
            else closeLibrary();
          }
        }}
      >
        <Icon name="library" />
        <span>{detail ?? label}</span>
        <span className="project-chevron" aria-hidden="true">
          ▾
        </span>
      </button>
      {expanded && (
        <section
          id="project-library"
          className="project-panel"
          aria-label="Project library"
          tabIndex={showingHistory ? 0 : undefined}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              if (currentOpening.current) {
                closeHistory(true);
              } else {
                closeLibrary();
              }
            }
          }}
        >
          <div className="project-panel-heading">
            <h2>Project library</h2>
            <button type="button" aria-label="Hide project library" onClick={closeLibrary}>
              ×
            </button>
          </div>
          {project && (
            <button
              type="button"
              disabled={!ready || busy || uncertain || retry || pendingRestore || lostRestore || Boolean(openRetryId)}
              onClick={() => (closeDocument ? closeDocument() : run(() => editor.closeProject()))}
            >
              Close project…
            </button>
          )}
          {project && (
            <button
              type="button"
              className="saved-versions-toggle"
              aria-expanded={showingHistory}
              aria-controls={showingHistory ? historyId : undefined}
              aria-disabled={!canOpenHistory && !showingHistory}
              onClick={(event) => toggleHistory(event.currentTarget)}
            >
              Saved versions
            </button>
          )}
          {showingHistory && (
            <SavedVersionsPanel
              id={historyId}
              history={history}
              dirty={project?.dirty === true}
              onDismiss={() => closeHistory(true)}
              restore={{ available: restoreReady && canRestoreInWindow(), open: openRestore }}
            />
          )}
          {status === "ready" && (listing || ids === null) && (
            <button type="button" disabled={busy || listing} onClick={() => void editor.listProjects()}>
              {listing ? "Checking library…" : "List projects"}
            </button>
          )}
          {ids?.length === 0 && <p>No saved projects.</p>}
          {ids && ids.length > 0 && (
            <ul>
              {ids.map((id) => (
                <li key={id}>
                  <button
                    type="button"
                    disabled={
                      !ready || busy || uncertain || retry || pendingRestore || lostRestore || Boolean(openRetryId)
                    }
                    onClick={() => run(() => editor.openProject(id))}
                  >
                    Open Project {id}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </section>
      )}
      {restoring && (
        <ProjectDialog
          title={`Restore Save ${restoring.selection.source.number}?`}
          cancel={() => closeRestore(restoring, restoreOpeningIsCurrent(restoring))}
          focusAfterCancel={restoring.returnFocus}
          actions={
            <button type="button" onClick={() => confirmRestore(restoring)}>
              Restore Save
            </button>
          }
        >
          Restore Save {restoring.selection.source.number} in Project {restoring.owner.project}. This replaces the
          working score.
          {restoring.dirty ? " Your unsaved edits will be replaced." : ""} All saved versions are kept. You can Undo a
          change.
        </ProjectDialog>
      )}
      {prompt?.kind === "close" && (
        <ProjectDialog
          title="Close project?"
          cancel={() =>
            void editor.resolveClose("cancel").then(() => {
              if (expanded) trigger.current?.focus();
              else focusScore();
            })
          }
          actions={
            <>
              <button type="button" onClick={() => run(() => editor.resolveClose("save"))}>
                Save and Close
              </button>
              <button type="button" onClick={() => run(() => editor.resolveClose("discard"))}>
                Discard and Close
              </button>
            </>
          }
        >
          Save the current changes or discard them before closing the project.
        </ProjectDialog>
      )}
      {prompt?.kind === "recovery" && !flow.recoveryRetry && (
        <ProjectDialog
          title={`Recover Project ${prompt.offer.id}?`}
          cancel={() => void editor.resolveRecovery("dismiss").then(() => trigger.current?.focus())}
          actions={
            <>
              <button type="button" disabled={busy} onClick={() => run(() => editor.resolveRecovery("recover"))}>
                Recover work
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => run(() => editor.resolveRecovery("discardRecovery"))}
              >
                {prompt.offer.hasSaved ? "Discard and Open Saved" : "Discard recovered work"}
              </button>
            </>
          }
          busy={busy}
        >
          This project has unsaved work from an earlier session. Recover it as edits or explicitly discard it.
        </ProjectDialog>
      )}
      {prompt?.kind === "recovery" && flow.recoveryRetry && (
        <ProjectDialog
          title={`Recover Project ${prompt.offer.id}?`}
          busy={busy}
          cancel={() => void editor.retryRecovery().then(() => trigger.current?.focus())}
          cancelLabel="Check recovery result"
          cancelOnEscape={false}
          actions={null}
        >
          {flow.error ?? "Checking the pending recovery decision…"}
        </ProjectDialog>
      )}
    </section>
  );
}

export function ProjectDialog({
  title,
  children,
  actions,
  cancel,
  cancelLabel = "Cancel",
  cancelOnEscape = true,
  busy = false,
  restoreFocus = false,
  focusAfterCancel,
}: {
  readonly title: string;
  readonly children: ReactNode;
  readonly actions: ReactNode;
  readonly cancel: () => void;
  readonly cancelLabel?: string;
  readonly cancelOnEscape?: boolean;
  readonly busy?: boolean;
  readonly restoreFocus?: boolean;
  readonly focusAfterCancel?: () => HTMLButtonElement | null;
}) {
  const previous = useRef<Element | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const heading = useId();
  useEffect(() => {
    const element = dialog.current;
    const origin = document.activeElement;
    previous.current = origin;
    element?.showModal();
    cancelButton.current?.focus();
    return () => {
      const focused = document.activeElement;
      element?.close();
      if (
        focusAfterCancel &&
        focused !== origin &&
        document.activeElement === origin &&
        origin instanceof HTMLElement &&
        !focusAfterCancel()
      ) {
        origin.blur();
      }
      if (
        restoreFocus &&
        origin instanceof HTMLElement &&
        origin.isConnected &&
        document.activeElement === document.body
      ) {
        origin.focus({ preventScroll: true });
      }
    };
  }, [restoreFocus, focusAfterCancel]);

  function dismiss() {
    const element = dialog.current;
    const focused = document.activeElement;
    cancel();
    if (!focusAfterCancel || !element) return;
    element.close();
    const target = focusAfterCancel();
    const active = document.activeElement;
    if (
      target &&
      (focused === document.body || element.contains(focused)) &&
      (active === document.body || active === previous.current || element.contains(active))
    ) {
      target.focus({ preventScroll: true });
    }
  }

  return (
    <dialog
      ref={dialog}
      className="project-dialog"
      aria-labelledby={heading}
      onKeyDown={(event) => {
        if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
      }}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy && cancelOnEscape) dismiss();
      }}
    >
      <h2 id={heading}>{title}</h2>
      <p>{children}</p>
      <div className="project-decisions">
        <button ref={cancelButton} type="button" disabled={busy} onClick={dismiss}>
          {cancelLabel}
        </button>
        {actions}
      </div>
    </dialog>
  );
}
