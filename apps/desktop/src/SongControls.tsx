import { type ReactNode, useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { Editor } from "./editor/editor.ts";
import { isMac, isSaveShortcut } from "./editor/keys.ts";
import type { ProjectStatus } from "./session/protocol.ts";

export function Transport({ editor, ready }: { editor: Editor; ready: boolean }) {
  const { phase, bar, progress, loop } = useSyncExternalStore(editor.subscribePlayback, editor.playback);
  const active = phase === "playing" || phase === "starting";
  return (
    <section className="transport" aria-label="MIDI preview">
      <button
        type="button"
        className="play"
        aria-label={active ? "Stop MIDI preview" : "Play MIDI preview"}
        title="Space when the score has focus"
        disabled={!ready}
        onPointerDown={(event) => event.preventDefault()}
        onClick={() => editor.togglePlayback()}
      >
        <span aria-hidden="true">{active ? "■" : "▶"}</span>
        {active ? "Stop" : "Play"}
      </button>
      <div className="playback-position">
        <span>MIDI preview</span>
        <div className="playback-bar">{phase === "starting" ? "Starting…" : `Bar ${bar ?? "—"}`}</div>
        <progress aria-label="Preview bar progress" max={1} value={progress} />
      </div>
      <button
        type="button"
        aria-label="Loop bar"
        aria-pressed={loop}
        title="Repeat the selected bar"
        disabled={!ready || active}
        onPointerDown={(event) => event.preventDefault()}
        onClick={() => editor.toggleLoop()}
      >
        Loop
      </button>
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
        <span>{summary}</span>
        <span aria-hidden="true">▾</span>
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

function ProjectDialog({
  title,
  children,
  actions,
  cancel,
  busy = false,
}: {
  readonly title: string;
  readonly children: ReactNode;
  readonly actions: ReactNode;
  readonly cancel: () => void;
  readonly busy?: boolean;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    cancelButton.current?.focus();
    return () => element?.close();
  }, []);
  return (
    <dialog
      ref={dialog}
      className="project-dialog"
      aria-labelledby="project-question"
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) cancel();
      }}
    >
      <h2 id="project-question">{title}</h2>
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
