import { type ReactNode, useCallback, useEffect, useId, useRef, useState, useSyncExternalStore } from "react";
import { barTarget, currentStop, type Editor, type EditorState, type Gesture } from "./editor/editor.ts";
import { isMac, isSaveShortcut } from "./editor/keys.ts";
import type { ProjectStatus } from "./session/protocol.ts";
import { command, Tool } from "./workspace/Frame.tsx";
import { Icon } from "./workspace/Icons.tsx";
import { activeTrackName } from "./workspace/overview.ts";

export function Transport({
  editor,
  state,
  onNavigate,
}: {
  readonly editor: Editor;
  readonly state: EditorState | null;
  readonly onNavigate: (gesture: Gesture) => Promise<void>;
}) {
  const { phase, bar, progress, loop, loopTarget } = useSyncExternalStore(editor.subscribePlayback, editor.playback);
  const following = useSyncExternalStore(editor.subscribeFollow, () => editor.follow()?.enabled ?? false);
  const canFollow = useSyncExternalStore(editor.subscribeFollowAvailability, editor.followAvailable);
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
  const source = state ? activeTrackName(state) : null;
  const allTracks = Boolean(state && state.page.score.parts.length > 1);
  const tempo = state?.page.constantQuarterTempo;
  const tempoLabel = tempo === undefined ? "Tempo unavailable" : tempo === null ? "Variable tempo" : `♩ = ${tempo}`;
  return (
    <section className="transport" aria-label={allTracks ? "MIDI preview, all tracks" : "MIDI preview"}>
      <fieldset className="tools transport-tools" aria-label="Preview and bar navigation">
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
          disabled={!state}
          onUse={() => editor.togglePlayback()}
        >
          <Icon name={active ? "stop" : "play"} />
        </Tool>
        <Tool label="Next bar" hint={`${command}→`} disabled={last} onUse={() => void onNavigate({ do: "bar", by: 1 })}>
          <Icon name="next" />
        </Tool>
        <Tool
          label={loopLabel}
          hint={loopHint}
          pressed={loop}
          disabled={!state || active}
          onUse={() => editor.toggleLoop()}
        >
          <Icon name="loop" />
        </Tool>
        <Tool
          label="Follow playback"
          hint={following ? "Pause following and return to editing" : "Resume following the playing bar"}
          pressed={following}
          disabled={!active || (!following && !canFollow)}
          onUse={() => editor.setFollowing(!editor.follow()?.enabled)}
        >
          <span aria-hidden="true">◎</span>
        </Tool>
      </fieldset>
      <div className="playback-position">
        <div className="preview-line">
          {source && (
            <strong className="preview-source" title={source}>
              {source}
            </strong>
          )}
          <span>
            {loop && loopBars ? `Loop ${loopBars} · All tracks` : allTracks ? "MIDI · All tracks" : "MIDI preview"}
          </span>
        </div>
        <div className="preview-line">
          <span className="preview-tempo">{tempoLabel}</span>
          <div className="playback-bar">
            {phase === "starting" ? "Starting…" : `Bar ${bar ?? position ?? "—"}`}
            {allTracks && !active && caret && <span> · Beat {caret.beat}</span>}
          </div>
        </div>
        <progress aria-label="Preview bar progress" max={1} value={progress} />
      </div>
    </section>
  );
}

export function SongFeedback({ editor }: { editor: Editor }) {
  const project = useSyncExternalStore(editor.subscribe, editor.project);
  const message = useSyncExternalStore(editor.subscribePlayback, () => editor.playback().message);
  const error = project.error ?? message;
  const text = error ?? project.notice?.text;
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
}

export function Projects({ editor, project, ready, focusScore }: ProjectProps) {
  const flow = useSyncExternalStore(editor.subscribe, editor.project);
  const [expanded, setExpanded] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);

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
    const nativeClose = () => run(() => editor.closeProject());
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
      if (!event.repeat) void editor.saveProject();
    };
    window.addEventListener("tooloud-close-request", nativeClose);
    window.addEventListener("keydown", saveKey);
    return () => {
      window.removeEventListener("tooloud-close-request", nativeClose);
      window.removeEventListener("keydown", saveKey);
    };
  }, [editor, run]);

  const { busy, ids, listing, prompt, status } = flow;
  const uncertain = status === "uncertain";
  const retry = status === "retrySave";
  const label = project ? `Project ${project.id}` : "Unsaved score";
  const detail = uncertain
    ? "Uncertain"
    : retry
      ? "Save unknown"
      : project?.dirty
        ? "Edited"
        : project
          ? "Saved"
          : null;
  const summary = detail ? `${label} · ${detail}` : label;

  function toggleLibrary() {
    setExpanded(!expanded);
    if (!expanded && status === "ready") void editor.listProjects();
  }

  return (
    <section className="projects" aria-label="Projects">
      {uncertain ? (
        <button
          type="button"
          className="save-project"
          title="Release the project and preserve the work on disk for recovery"
          disabled={busy}
          onClick={() => run(() => editor.leaveUncertainProject())}
        >
          Leave for recovery
        </button>
      ) : (
        <button
          type="button"
          className="save-project"
          title={retry ? "Check the outcome of the same Save" : isMac ? "Save project (⌘S)" : "Save project (Ctrl+S)"}
          aria-label={retry ? "Check Save result" : "Save project"}
          disabled={!ready || busy}
          onPointerDown={(event) => event.preventDefault()}
          onClick={() => void editor.saveProject()}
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
            setExpanded(false);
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
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              setExpanded(false);
              trigger.current?.focus();
            }
          }}
        >
          <div className="project-panel-heading">
            <h2>Project library</h2>
            <button type="button" aria-label="Hide project library" onClick={toggleLibrary}>
              ×
            </button>
          </div>
          {project && (
            <button
              type="button"
              disabled={busy || uncertain || retry}
              onClick={() => run(() => editor.closeProject())}
            >
              Close project…
            </button>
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
                    disabled={busy || uncertain || retry}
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
      {prompt?.kind === "recovery" && (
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
    </section>
  );
}

export function ProjectDialog({
  title,
  children,
  actions,
  cancel,
  busy = false,
  restoreFocus = false,
}: {
  readonly title: string;
  readonly children: ReactNode;
  readonly actions: ReactNode;
  readonly cancel: () => void;
  readonly busy?: boolean;
  readonly restoreFocus?: boolean;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const heading = useId();
  useEffect(() => {
    const element = dialog.current;
    const previous = document.activeElement;
    element?.showModal();
    cancelButton.current?.focus();
    return () => {
      element?.close();
      if (
        restoreFocus &&
        previous instanceof HTMLElement &&
        previous.isConnected &&
        document.activeElement === document.body
      ) {
        previous.focus({ preventScroll: true });
      }
    };
  }, [restoreFocus]);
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
        if (!busy) cancel();
      }}
    >
      <h2 id={heading}>{title}</h2>
      <p>{children}</p>
      <div className="project-decisions">
        <button ref={cancelButton} type="button" disabled={busy} onClick={cancel}>
          Cancel
        </button>
        {actions}
      </div>
    </dialog>
  );
}
