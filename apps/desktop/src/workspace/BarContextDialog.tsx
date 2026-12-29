import { useId, useLayoutEffect, useRef, useState } from "react";
import type { BarContextDraft, Editor, EditorState, TextEditResult } from "../editor/editor.ts";
import { isSaveShortcut } from "../editor/keys.ts";
import { BAR_CONTEXT_LABELS, barContextValues } from "./bar-context-values.ts";
import "./song-information.css";

export function BarContextDialog({
  editor,
  basis,
  track,
  stillPlaced,
  onClose,
  restoreFocus,
}: {
  readonly editor: Editor;
  readonly basis: BarContextDraft;
  readonly track: string;
  readonly stillPlaced: (state: EditorState) => boolean;
  readonly onClose: () => void;
  readonly restoreFocus: (applied: boolean, dialog: HTMLDialogElement) => void;
}) {
  const { kind, number, bar } = basis;
  const { current, options, inherited } = barContextValues(basis);
  const [value, setValue] = useState(current.value);
  const [pending, setPending] = useState(false);
  const [result, setResult] = useState<Exclude<TextEditResult, { kind: "applied" }> | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLSelectElement>(null);
  const status = useRef<HTMLParagraphElement>(null);
  const submitting = useRef(false);
  const applied = useRef(false);
  const heading = useId();
  const context = useId();
  const scope = useId();
  const inheritedHelp = useId();
  const uncertain = result?.kind === "uncertain";
  const retired = result?.kind === "conflict" || result?.kind === "blocked";
  const locked = pending || uncertain || retired;
  const choice = value === current.value ? undefined : options.find((option) => option.value === value)?.choice;

  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    input.current?.focus({ preventScroll: true });
    return () => {
      if (!element) return;
      const focused = document.activeElement;
      const ownedFocus = focused === document.body || element.contains(focused);
      element.close();
      if (ownedFocus) restoreFocus(applied.current, element);
    };
  }, [restoreFocus]);

  function close() {
    if (!submitting.current && editor.finishBarContext(basis)) onClose();
  }

  async function submit(check: boolean) {
    if (submitting.current || retired || Boolean(uncertain) !== check) return;
    const run = check
      ? () => editor.checkBarContext(basis)
      : choice && (() => editor.applyBarContext(basis, choice, stillPlaced));
    if (!run) return;
    submitting.current = true;
    setPending(true);
    setResult(null);
    status.current?.focus({ preventScroll: true });
    try {
      const answer = await run();
      if (answer.kind === "applied") {
        applied.current = true;
        if (editor.finishBarContext(basis)) onClose();
      } else {
        setResult(answer);
      }
    } finally {
      submitting.current = false;
      setPending(false);
    }
  }

  return (
    <dialog
      className="song-information-dialog bar-context-dialog"
      ref={dialog}
      aria-labelledby={heading}
      aria-describedby={`${context} ${scope}`}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.nativeEvent.isComposing) return;
        if (isSaveShortcut(event.nativeEvent)) event.preventDefault();
        if (event.key === "Escape") {
          event.preventDefault();
          if (!event.repeat) close();
        }
        if (event.repeat && (event.key === "Enter" || (event.key === " " && event.target instanceof HTMLButtonElement)))
          event.preventDefault();
      }}
      onKeyUp={(event) => event.stopPropagation()}
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void submit(false);
        }}
      >
        <header className="bar-context-heading">
          <h2 id={heading}>{BAR_CONTEXT_LABELS[kind]}</h2>
          <p id={context}>
            Bar {number} · {track}
          </p>
        </header>
        <p id={scope}>
          {kind === "meter"
            ? "Changes this bar across all tracks and voices."
            : `Changes this staff from bar ${number} until the next written ${kind === "key" ? "key" : "clef"} change. A change in the next bar limits the edit to this bar.`}
        </p>
        {kind === "meter" && bar.meterEdit === "equalLength" && (
          <p>Written or changing tempo limits this edit to signatures of the same bar length.</p>
        )}
        <dl className="bar-context-current">
          <dt>Current {kind === "key" ? "written key" : BAR_CONTEXT_LABELS[kind].toLowerCase()}</dt>
          <dd>{current.label}</dd>
        </dl>
        <label>
          {kind === "key" ? "Written key" : BAR_CONTEXT_LABELS[kind]}
          <select
            ref={input}
            aria-describedby={inherited ? inheritedHelp : undefined}
            value={value}
            disabled={locked}
            onChange={(event) => {
              setValue(event.currentTarget.value);
              if (result?.kind === "refused") setResult(null);
            }}
          >
            {!options.some((option) => option.value === current.value) && (
              <option value={current.value} disabled>
                {current.label}
              </option>
            )}
            {options.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </label>
        {inherited && (
          <p id={inheritedHelp} className="bar-context-inherit">
            Inherit previous uses {inherited} and removes the written sign in this bar.
          </p>
        )}
        <p className="song-information-status" ref={status} tabIndex={-1} role={result ? "alert" : "status"}>
          {pending ? "Checking edit result…" : result?.message}
        </p>
        <div className="song-information-actions">
          <button type="button" onClick={close} disabled={pending || uncertain}>
            {retired ? "Close" : "Cancel"}
          </button>
          {uncertain ? (
            <button type="button" onClick={() => void submit(true)}>
              Check edit result
            </button>
          ) : (
            !retired && (
              <button className="bar-context-apply" type="submit" disabled={pending || !choice}>
                Apply
              </button>
            )
          )}
        </div>
      </form>
    </dialog>
  );
}
