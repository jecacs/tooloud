import { useId, useLayoutEffect, useRef, useState } from "react";
import type { Editor } from "../editor/editor.ts";
import { isSaveShortcut } from "../editor/keys.ts";
import type { ScoreExportState } from "../editor/score-export.ts";
import {
  type ScoreExportFormat,
  type ScoreExportIssue,
  scoreExportFileName,
  validScoreExportStem,
} from "../session/score-export.ts";
import "./score-export.css";

const FORMAT = {
  midi: {
    name: "MIDI (.mid)",
    limits:
      "Includes performed repeats. Omits note spelling, fingering, staves, voices, written rests, repeat signs and instrument sounds.",
  },
  musicXml: {
    name: "MusicXML (.musicxml)",
    limits:
      "Keeps written bars and repeat signs. Keeps string and fret numbers. Independent TAB layout, tuning, capo and fretboard limits stay with the original score.",
  },
} satisfies Record<ScoreExportFormat, { name: string; limits: string }>;

const BUSY = {
  reviewing: "Preparing export review…",
  writing: "Writing the approved file…",
  checking: "Checking the export result…",
  cancelling: "Resolving the export request…",
};

function Issues({ issues, blocked }: { readonly issues: readonly ScoreExportIssue[]; readonly blocked: boolean }) {
  const heading = useId();
  return (
    <div className="score-export-issues">
      <h3 id={heading}>{blocked ? "What needs attention" : "Changes in the exported file"}</h3>
      {/* biome-ignore lint/a11y/noNoninteractiveTabindex: keyboard scrolling is required for long reports */}
      <section aria-labelledby={heading} tabIndex={0}>
        <ul>
          {issues.map(({ code, message, count, part, bar, voice }) => {
            const location = [
              part === undefined ? "" : `part ${part}`,
              bar === undefined ? "" : `bar ${bar}`,
              voice === undefined ? "" : `voice ${voice}`,
            ].filter(Boolean);
            return (
              <li key={code}>
                <span>{message}</span>
                <small>
                  {count} {count === 1 ? "occurrence" : "occurrences"}
                  {location.length > 0 && ` · first in ${location.join(", ")}`}
                </small>
              </li>
            );
          })}
        </ul>
      </section>
    </div>
  );
}

export function ScoreExportDialog({
  editor,
  state,
  navigationRefused,
  restoreFocus,
}: {
  readonly editor: Editor;
  readonly state: ScoreExportState;
  readonly navigationRefused: boolean;
  readonly restoreFocus: (dialog: HTMLDialogElement) => void;
}) {
  const { basis, phase, review, request, unresolved, canLeave } = state;
  const [format, setFormat] = useState<ScoreExportFormat>("midi");
  const [stem, setStem] = useState("");
  const [nameTouched, setNameTouched] = useState(false);
  const [acknowledged, setAcknowledged] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  const name = useRef<HTMLInputElement>(null);
  const status = useRef<HTMLParagraphElement>(null);
  const composing = useRef(false);
  const heading = useId();
  const nameRules = useId();
  const editable = phase === "input" || phase === "failure";
  const unconfirmed = phase === "unresolved";
  const cancellable =
    editable || phase === "reviewing" || phase === "ready" || (unconfirmed && unresolved === "review");
  const busy = phase === "reviewing" || phase === "writing" || phase === "checking" || phase === "cancelling";
  const valid = validScoreExportStem(stem);
  const nameInvalid = nameTouched && !valid;
  const fileName = review?.fileName ?? (request && scoreExportFileName(request.format, request.stem));
  const destination =
    (review?.folder ?? basis.folder) === "homeExports" ? "Home / Too Loud Exports" : "Preview export folder";
  const issues = state.issues ?? review?.issues ?? [];
  const message = busy
    ? BUSY[phase]
    : phase === "ready"
      ? "Review the file and approve its creation."
      : phase === "complete"
        ? "File exported. You can open it from the folder below."
        : state.message;

  useLayoutEffect(() => {
    const element = dialog.current;
    if (!element) return;
    element.showModal();
    return () => {
      const focused = document.activeElement;
      const ownsFocus = focused === document.body || element.contains(focused);
      element.close();
      if (ownsFocus) restoreFocus(element);
    };
  }, [restoreFocus]);

  // A new stage receives focus away from the newly available approval controls.
  useLayoutEffect(() => {
    if (phase === "input") name.current?.focus();
    else status.current?.focus();
  }, [phase]);

  const close = () => {
    if (phase === "complete") editor.finishScoreExport(basis);
    else if (cancellable) void editor.cancelScoreExport(basis);
  };

  return (
    <dialog
      className="score-export-dialog"
      ref={dialog}
      aria-labelledby={heading}
      onCompositionStart={() => {
        composing.current = true;
      }}
      onCompositionEnd={() => {
        composing.current = false;
      }}
      onCancel={(event) => {
        event.preventDefault();
        if (!composing.current) close();
      }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.nativeEvent.isComposing || composing.current) return;
        if (isSaveShortcut(event.nativeEvent)) event.preventDefault();
        if (event.key === "Escape") {
          event.preventDefault();
          if (!event.repeat) close();
        }
        if (event.repeat && (event.key === "Enter" || event.key === " ") && event.target instanceof HTMLButtonElement) {
          event.preventDefault();
        }
      }}
      onKeyUp={(event) => event.stopPropagation()}
    >
      <div className="score-export-content">
        <h2 id={heading}>Export score</h2>
        {navigationRefused && (
          <p className="score-export-status" role="alert">
            Resolve or close the score export first.
          </p>
        )}
        {message && (
          <p ref={status} className="score-export-status" tabIndex={-1} role={phase === "failure" ? "alert" : "status"}>
            {message}
          </p>
        )}
        {issues.length > 0 && phase === "failure" && <Issues issues={issues} blocked />}
        {editable && (
          <div className="score-export-fields">
            <label>
              Format
              <select
                value={format}
                onChange={(event) => setFormat(event.currentTarget.value === "midi" ? "midi" : "musicXml")}
              >
                <option value="midi">{FORMAT.midi.name}</option>
                <option value="musicXml">{FORMAT.musicXml.name}</option>
              </select>
            </label>
            <label>
              File name
              <input
                ref={name}
                type="text"
                dir="auto"
                autoComplete="off"
                spellCheck={false}
                aria-describedby={nameRules}
                aria-invalid={nameInvalid}
                value={stem}
                onBlur={() => {
                  if (stem) setNameTouched(true);
                }}
                onChange={(event) => setStem(event.currentTarget.value)}
                onPaste={(event) => {
                  if (/[\r\n]/u.test(event.clipboardData.getData("text"))) event.preventDefault();
                }}
                onDrop={(event) => {
                  if (/[\r\n]/u.test(event.dataTransfer.getData("text"))) event.preventDefault();
                }}
              />
            </label>
            <p id={nameRules} className="score-export-note" data-invalid={nameInvalid || undefined}>
              Up to 80 UTF-8 bytes. Start and end with a letter or number. Spaces, hyphens and underscores are allowed
              inside. The extension is added for you.
            </p>
          </div>
        )}
        <dl className="score-export-facts">
          {fileName && (
            <div>
              <dt>{phase === "failure" ? "Requested file" : "File"}</dt>
              <dd dir="auto">{fileName}</dd>
            </div>
          )}
          <div>
            <dt>Folder</dt>
            <dd>{destination}</dd>
          </div>
          <div>
            <dt>Scope</dt>
            <dd>Whole score · revision {basis.revision}</dd>
          </div>
          {review && !editable && (
            <>
              <div>
                <dt>Parts</dt>
                <dd>{review.parts}</dd>
              </div>
              <div>
                <dt>Written bars</dt>
                <dd>{review.writtenBars}</dd>
              </div>
              <div>
                <dt>Performed bars</dt>
                <dd>{review.performedBars}</dd>
              </div>
              <div>
                <dt>File size</dt>
                <dd>{review.bytes.toLocaleString()} bytes</dd>
              </div>
            </>
          )}
        </dl>
        {phase !== "complete" && (
          <p className="score-export-note">{FORMAT[editable ? format : (request?.format ?? format)].limits}</p>
        )}
        {issues.length > 0 && !editable && phase !== "complete" && <Issues issues={issues} blocked={false} />}
        {unconfirmed && canLeave && (
          <label className="score-export-confirm-leave">
            <input
              type="checkbox"
              checked={acknowledged}
              onChange={(event) => setAcknowledged(event.currentTarget.checked)}
            />
            I will check the destination manually before exporting again.
          </label>
        )}
        <div className="score-export-actions">
          {cancellable && (
            <button type="button" onClick={close}>
              Cancel
            </button>
          )}
          {editable && (
            <button
              className="score-export-primary"
              type="button"
              disabled={!valid}
              onClick={() => {
                if (!composing.current) void editor.reviewScoreExport(basis, format, stem);
              }}
            >
              Review export
            </button>
          )}
          {phase === "ready" && (
            <button
              className="score-export-primary"
              type="button"
              onClick={() => void editor.approveScoreExport(basis)}
            >
              Export file
            </button>
          )}
          {unconfirmed && (
            <>
              {canLeave && (
                <button type="button" disabled={!acknowledged} onClick={() => editor.leaveScoreExport(basis)}>
                  Leave without confirmation
                </button>
              )}
              {unresolved !== "review" && (
                <button type="button" onClick={() => void editor.resolveScoreExport(basis)}>
                  Resolve without retry
                </button>
              )}
              <button
                className="score-export-primary"
                type="button"
                onClick={() => {
                  setAcknowledged(false);
                  void editor.checkScoreExport(basis);
                }}
              >
                Check result
              </button>
            </>
          )}
          {phase === "complete" && (
            <button className="score-export-primary" type="button" onClick={close}>
              Done
            </button>
          )}
        </div>
      </div>
    </dialog>
  );
}
