import { useId, useLayoutEffect, useRef, useState } from "react";
import type { Editor, EditorState, StructureDraft } from "../editor/editor.ts";
import { isSaveShortcut } from "../editor/keys.ts";
import type { GuitarPreset, StructureAction } from "../session/protocol.ts";
import { activeTrack, trackName } from "./overview.ts";
import { SCORES } from "./score-examples.ts";
import { ignoreRepeatedActivation } from "./TrackButtons.tsx";
import "./song-information.css";
import "./track-actions.css";

const presets = [
  "guitar",
  "electricGuitar6",
  "electricGuitar7",
  "electricGuitar8",
  "electricGuitar9",
  "bass4",
] as const satisfies readonly GuitarPreset[];

const presetNames = new Map(SCORES.map(({ choice, title }) => [choice, title]));

export function TrackActionOpener({
  label,
  add = false,
  disabled,
  expanded,
  open,
}: {
  readonly label: string;
  readonly add?: boolean;
  readonly disabled: boolean;
  readonly expanded: HTMLButtonElement | null;
  readonly open: (button: HTMLButtonElement) => void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  return (
    <button
      type="button"
      className="track-actions-opener"
      aria-haspopup="dialog"
      aria-label={label}
      aria-expanded={expanded !== null && expanded === button.current}
      aria-disabled={disabled}
      title={label}
      ref={button}
      onKeyDown={ignoreRepeatedActivation}
      onClick={(event) => {
        if (!disabled) open(event.currentTarget);
      }}
    >
      <span aria-hidden="true">{add ? "+" : "⋯"}</span>
    </button>
  );
}

export function TrackActionsDialog({
  editor,
  source,
  entry,
  acquire,
  canConfirm,
  onDismiss,
  onApply,
}: {
  readonly editor: Editor;
  readonly source: EditorState;
  readonly entry: "inspector" | "add" | "row";
  readonly acquire: (action: StructureAction) => StructureDraft | null;
  readonly canConfirm: () => boolean;
  readonly onDismiss: (dialog: HTMLDialogElement) => void;
  readonly onApply: (basis: StructureDraft) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const held = useRef<StructureDraft | null>(null);
  const closed = useRef(false);
  const composing = useRef(false);
  const [preset, setPreset] = useState<GuitarPreset>("guitar");
  const [confirming, setConfirming] = useState(false);
  const [failure, setFailure] = useState(false);
  const heading = useId();
  const description = useId();
  const presetId = useId();
  const { part, index } = activeTrack(source);
  const count = source.page.score.parts.length;

  useLayoutEffect(() => {
    const element = dialog.current;
    if (!element) return;
    // Let the owner restore focus after checking clipping. Native restoration can scroll an old row into view.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    element.showModal();
    const actions = ".track-action-row button:enabled, .close-track-actions";
    const initial = entry === "row" ? actions : `select:enabled, ${actions}`;
    element.querySelector<HTMLElement>(initial)?.focus({ preventScroll: true });
    return () => {
      element.close();
      if (held.current) editor.finishStructure(held.current);
    };
  }, [editor, entry]);

  useLayoutEffect(() => {
    if (confirming) cancel.current?.focus({ preventScroll: true });
  }, [confirming]);

  function close() {
    closed.current = true;
    dialog.current?.close();
  }

  function dismiss() {
    const element = dialog.current;
    if (closed.current || !element) return;
    if (held.current && !editor.finishStructure(held.current)) return;
    held.current = null;
    // The effect cleanup closes the dialog. Record focus ownership while its input still owns focus.
    closed.current = true;
    onDismiss(element);
  }

  function begin(action: StructureAction) {
    if (closed.current || held.current || composing.current) return;
    const basis = acquire(action);
    if (!basis) {
      setFailure(true);
      return;
    }
    if (action.do === "deletePart") {
      held.current = basis;
      setFailure(false);
      setConfirming(true);
      return;
    }
    close();
    onApply(basis);
  }

  function confirm() {
    const basis = held.current;
    if (closed.current || composing.current || !basis || failure) return;
    if (!canConfirm()) {
      setFailure(true);
      return;
    }
    held.current = null;
    close();
    onApply(basis);
  }

  return (
    <dialog
      className="song-information-dialog track-actions-dialog"
      aria-labelledby={heading}
      aria-describedby={confirming ? description : undefined}
      ref={dialog}
      onCompositionStart={() => {
        composing.current = true;
      }}
      onCompositionEnd={() => {
        composing.current = false;
      }}
      onKeyDown={(event) => {
        event.stopPropagation();
        const composingKey = composing.current || event.nativeEvent.isComposing || event.keyCode === 229;
        if (
          isSaveShortcut(event.nativeEvent) ||
          ((composingKey || event.repeat) && (event.key === "Enter" || event.key === " "))
        ) {
          event.preventDefault();
          return;
        }
        if (event.key === "Escape") {
          event.preventDefault();
          if (!event.repeat && !composingKey) dismiss();
        }
      }}
      onKeyUp={(event) => event.stopPropagation()}
      onCancel={(event) => {
        event.preventDefault();
        if (!composing.current) dismiss();
      }}
      onClose={() => {
        if (!dialog.current?.open) dismiss();
      }}
    >
      {confirming ? (
        <div className="track-action-options">
          <h2 id={heading}>Delete track {index + 1}?</h2>
          <p id={description}>
            Delete track {index + 1}, “{trackName(part.instrument, source, index, "full")}”, and every note on it in all
            bars. The shared bar grid stays in place.
          </p>
          {failure && <p role="alert">Track was not deleted. Return to the editing caret and reopen Track actions.</p>}
          <div className="song-information-actions">
            <button type="button" ref={cancel} onClick={dismiss}>
              Cancel
            </button>
            <button
              type="button"
              className="delete-track-confirm"
              aria-disabled={failure || undefined}
              onClick={confirm}
            >
              Delete
            </button>
          </div>
        </div>
      ) : (
        <div className="track-action-options">
          <h2 id={heading}>
            {entry === "row" ? `Track actions for ${trackName(part.instrument, source, index)}` : "Track actions"}
          </h2>
          <div className="track-preset">
            <label htmlFor={presetId}>Guitar preset</label>
            <select
              id={presetId}
              value={preset}
              disabled={count >= 8}
              onChange={(event) => {
                const value = presets.find((option) => option === event.currentTarget.value);
                if (value) setPreset(value);
              }}
            >
              {presets.map((option) => (
                <option key={option} value={option}>
                  {option === "guitar" ? "Standard guitar" : presetNames.get(option)}
                </option>
              ))}
            </select>
          </div>
          <button
            type="button"
            disabled={count >= 8}
            onClick={() => begin({ do: "addGuitar", part: part.part, preset })}
          >
            {preset === "bass4" ? "Add bass" : "Add guitar"}
          </button>
          <div className="track-action-row">
            <button
              type="button"
              disabled={index === 0}
              onClick={() => begin({ do: "movePart", part: part.part, direction: "up" })}
            >
              Move up
            </button>
            <button
              type="button"
              disabled={index === count - 1}
              onClick={() => begin({ do: "movePart", part: part.part, direction: "down" })}
            >
              Move down
            </button>
            <button
              type="button"
              disabled={count <= 1}
              onClick={() => begin({ do: "deletePart", part: part.part, confirmed: true })}
            >
              Delete track
            </button>
          </div>
          {failure && <p role="alert">Return to the editing caret and reopen Track actions.</p>}
          <div className="song-information-actions">
            <button type="button" className="close-track-actions" onClick={dismiss}>
              Close
            </button>
          </div>
        </div>
      )}
    </dialog>
  );
}
