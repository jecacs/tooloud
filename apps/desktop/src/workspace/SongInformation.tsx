import { useId, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { Editor, SongInformationDraft, SongInformationResult } from "../editor/editor.ts";
import { isSaveShortcut } from "../editor/keys.ts";
import { EMPTY_SONG_METADATA, type SongMetadata } from "../session/protocol.ts";
import "./song-information.css";

const FIELDS = [
  ["title", "Title"],
  ["artist", "Artist"],
  ["author", "Music by"],
] as const;

export function SongInformation({
  editor,
  metadata = EMPTY_SONG_METADATA,
  onEdit,
  editDisabled,
}: {
  readonly editor: Editor;
  readonly metadata: SongMetadata | undefined;
  readonly onEdit: () => void;
  readonly editDisabled: boolean;
}) {
  const heading = useId();
  // Queue availability can change before a score gesture publishes its new caret.
  const available = useSyncExternalStore(editor.subscribeSongInformationAvailability, editor.songInformationAvailable);
  return (
    <section className="song-information" aria-labelledby={heading}>
      <h2 id={heading}>Information</h2>
      <dl>
        {FIELDS.map(([field, label]) => (
          <div key={field}>
            <dt>{label}</dt>
            <dd dir="auto" title={metadata[field] || undefined}>
              {metadata[field] || <span className="panel-sr">Empty</span>}
            </dd>
          </div>
        ))}
      </dl>
      <button type="button" onClick={onEdit} disabled={editDisabled || !available}>
        Edit song information
      </button>
    </section>
  );
}

export function SongInformationDialog({
  editor,
  basis: initial,
  onClose,
  restoreFocus,
}: {
  readonly editor: Editor;
  readonly basis: SongInformationDraft;
  readonly onClose: () => void;
  readonly restoreFocus: () => void;
}) {
  const [basis, setBasis] = useState(initial);
  const [fields, setFields] = useState(initial.values);
  const [pending, setPending] = useState(false);
  const [result, setResult] = useState<Exclude<SongInformationResult, { kind: "applied" }> | null>(null);
  const [inputError, setInputError] = useState<string | null>(null);
  const feedback = useSyncExternalStore(editor.subscribe, editor.project).error;
  const dialog = useRef<HTMLDialogElement>(null);
  const title = useRef<HTMLInputElement>(null);
  const status = useRef<HTMLParagraphElement>(null);
  const applying = useRef(false);
  const composing = useRef(false);
  const heading = useId();
  const instructions = useId();
  const uncertain = result?.kind === "uncertain";
  const conflict = result?.kind === "conflict";
  const blocked = result?.kind === "blocked";
  const feedbackText = result?.message ?? inputError ?? feedback;

  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    title.current?.focus();
    return () => {
      const focused = document.activeElement;
      const ownedFocus = focused === document.body || Boolean(element?.contains(focused));
      element?.close();
      if (ownedFocus) restoreFocus();
    };
  }, [restoreFocus]);

  function close() {
    if (!applying.current && editor.finishSongInformation(basis)) onClose();
  }

  async function apply() {
    if (applying.current || composing.current || conflict || blocked) return;
    applying.current = true;
    setPending(true);
    setResult(null);
    setInputError(null);
    status.current?.focus();
    try {
      const answer = await editor.applySongInformation(basis, fields);
      if (answer.kind === "applied" && editor.finishSongInformation(basis)) {
        onClose();
      } else if (answer.kind !== "applied") {
        setResult(answer);
      }
    } finally {
      applying.current = false;
      setPending(false);
    }
  }

  function reload() {
    const next = editor.reloadSongInformation(basis);
    if (!next) return;
    setBasis(next);
    setFields(next.values);
    setResult(null);
    setInputError(null);
    title.current?.focus();
  }

  function rejectMultiline(text: string) {
    if (!/[\r\n]/u.test(text)) return false;
    setInputError("Each field accepts one line. Paste a single line of text.");
    return true;
  }

  return (
    <dialog
      className="song-information-dialog"
      ref={dialog}
      aria-labelledby={heading}
      aria-describedby={instructions}
      onCompositionStart={() => {
        composing.current = true;
      }}
      onCompositionEnd={() => {
        composing.current = false;
      }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.nativeEvent.isComposing || composing.current) return;
        if (isSaveShortcut(event.nativeEvent)) event.preventDefault();
        if (event.key === "Escape") {
          event.preventDefault();
          if (!event.repeat) close();
        }
        if (
          (event.key === "Enter" && (event.repeat || event.target instanceof HTMLInputElement)) ||
          (event.key === " " && event.repeat && event.target instanceof HTMLButtonElement)
        ) {
          event.preventDefault();
        }
      }}
      onKeyUp={(event) => event.stopPropagation()}
      onCancel={(event) => {
        event.preventDefault();
        if (!composing.current) close();
      }}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void apply();
        }}
      >
        <h2 id={heading}>Edit song information</h2>
        <p id={instructions}>
          Apply updates all three fields together. Save the project afterward to keep the applied information.
        </p>
        {FIELDS.map(([field, label]) => (
          <label key={field}>
            {label}
            <input
              ref={field === "title" ? title : undefined}
              type="text"
              name={field}
              dir="auto"
              autoComplete="off"
              spellCheck={false}
              value={fields[field]}
              readOnly={pending || uncertain || conflict || blocked}
              onChange={(event) => {
                setFields({ ...fields, [field]: event.currentTarget.value });
                setInputError(null);
                if (result?.kind === "refused") setResult(null);
              }}
              onPaste={(event) => {
                if (rejectMultiline(event.clipboardData.getData("text"))) event.preventDefault();
              }}
              onDrop={(event) => {
                if (rejectMultiline(event.dataTransfer.getData("text"))) event.preventDefault();
              }}
            />
          </label>
        ))}
        <p className="song-information-status" ref={status} tabIndex={-1} role={feedbackText ? "alert" : "status"}>
          {pending ? "Checking song information…" : feedbackText}
        </p>
        <div className="song-information-actions">
          <button type="button" onClick={close} disabled={pending || uncertain}>
            {blocked ? "Close" : "Cancel"}
          </button>
          {conflict ? (
            <button type="button" onClick={reload}>
              Reload current information
            </button>
          ) : (
            !blocked && (
              <button type="submit" disabled={pending}>
                {uncertain ? "Check Apply result" : "Apply"}
              </button>
            )
          )}
        </div>
      </form>
    </dialog>
  );
}
